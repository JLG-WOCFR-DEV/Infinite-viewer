use crate::{Camera, WorldRect};

/// CSS pixels kept free on each side of a fitted photo while the chrome is visible.
pub const FOCUS_FIT_MARGIN_PX: f32 = 16.0;
pub const FOCUS_TRANSITION_SECONDS: f32 = 0.28;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusInspectKind {
    Fit,
    Fill,
    ActualSize,
}

#[must_use]
pub const fn focus_inspect_after_navigation(kind: FocusInspectKind, keep_view: bool) -> FocusInspectKind {
    if keep_view || matches!(kind, FocusInspectKind::Fill) {
        kind
    } else {
        FocusInspectKind::Fit
    }
}

/// How Ajuster treats the space around the photo and photos smaller than the viewport.
///
/// `upscale_small` is off by default: a 640 px photo or a 128 px icon is shown at
/// 100 % instead of being stretched to the viewport, which only spreads blur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusFitPolicy {
    /// CSS pixels kept free on each side of the fitted image.
    pub margin_px: f32,
    /// Allow Ajuster to enlarge a photo beyond one source pixel per physical pixel.
    pub upscale_small: bool,
}

impl Default for FocusFitPolicy {
    fn default() -> Self {
        Self {
            margin_px: FOCUS_FIT_MARGIN_PX,
            upscale_small: false,
        }
    }
}

/// Upper bound applied to a Fit so the photo never exceeds its actual size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActualSizeCap {
    pub displayed_source_width: f64,
    /// Vector sources map one design pixel to one CSS pixel rather than one physical pixel.
    pub css_pixels: bool,
}

/// Camera action for Focus inspect.
///
/// Missing source pixels must not refit: that collapse is what made 100 % look
/// like the photo vanished. Vector sources use CSS pixels so a 24 px icon does
/// not shrink to 12 CSS px on Retina, and a mockup's 100 % matches its design size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FocusInspectAction {
    /// Fit the photo; `cap` stops the fit at 100 % when the source is smaller than the viewport.
    Fit {
        cap: Option<ActualSizeCap>,
    },
    /// Cover the viewport while preserving the image aspect ratio.
    Fill,
    ActualSize {
        displayed_source_width: f64,
    },
    CssActualSize {
        displayed_source_width: f64,
    },
    Keep,
}

/// Resolves Ajuster / 100 % from known displayed source pixels.
///
/// `source_width`/`source_height` are oriented display pixels. Zero or missing
/// sizes keep the current camera rather than fitting to a degenerate viewport.
/// `vector` maps one design pixel to one CSS pixel instead of one physical pixel.
/// With `upscale_small == false`, Ajuster on a known source is capped at 100 %.
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "inspect inputs are independent; packing them would hide the camera contract"
)]
pub fn resolve_focus_inspect(
    kind: FocusInspectKind,
    source_width: Option<u32>,
    source_height: Option<u32>,
    quarter_turns: u8,
    crop_rect: [f32; 4],
    crop_editing: bool,
    vector: bool,
    upscale_small: bool,
) -> FocusInspectAction {
    match kind {
        FocusInspectKind::Fill => FocusInspectAction::Fill,
        FocusInspectKind::Fit => {
            if upscale_small {
                return FocusInspectAction::Fit { cap: None };
            }
            let known = source_width
                .filter(|value| *value > 0)
                .zip(source_height.filter(|value| *value > 0));
            let cap = known.map(|(width, height)| ActualSizeCap {
                displayed_source_width: displayed_source_pixels(
                    width,
                    height,
                    quarter_turns,
                    crop_rect,
                    crop_editing,
                )[0],
                css_pixels: vector,
            });
            FocusInspectAction::Fit { cap }
        }
        FocusInspectKind::ActualSize => {
            let Some(width) = source_width.filter(|value| *value > 0) else {
                return FocusInspectAction::Keep;
            };
            let Some(height) = source_height.filter(|value| *value > 0) else {
                return FocusInspectAction::Keep;
            };
            let displayed_source_width =
                displayed_source_pixels(width, height, quarter_turns, crop_rect, crop_editing)[0];
            if vector {
                FocusInspectAction::CssActualSize {
                    displayed_source_width,
                }
            } else {
                FocusInspectAction::ActualSize {
                    displayed_source_width,
                }
            }
        }
    }
}

/// Visible source pixels after orientation and crop.
///
/// Crop editing keeps the outer rectangle, so the full oriented source is used.
#[must_use]
pub fn displayed_source_pixels(
    source_width: u32,
    source_height: u32,
    quarter_turns: u8,
    crop_rect: [f32; 4],
    crop_editing: bool,
) -> [f64; 2] {
    let (width, height) = if quarter_turns % 2 == 1 {
        (f64::from(source_height), f64::from(source_width))
    } else {
        (f64::from(source_width), f64::from(source_height))
    };
    if crop_editing {
        return [width.max(1.0), height.max(1.0)];
    }
    let crop_width = f64::from(crop_rect[2]).clamp(0.000_1, 1.0);
    let crop_height = f64::from(crop_rect[3]).clamp(0.000_1, 1.0);
    [(width * crop_width).max(1.0), (height * crop_height).max(1.0)]
}

/// Zoom that maps one displayed source pixel to one physical pixel.
///
/// `world_width` is the on-screen quad in world units. Camera zoom is expressed
/// in CSS pixels per world unit; `dpi_scale` converts CSS pixels to physical pixels.
#[must_use]
pub fn actual_size_zoom(world_width: f64, displayed_source_width: f64, dpi_scale: f32) -> f64 {
    let dpi = f64::from(dpi_scale.max(0.25));
    (displayed_source_width / (world_width.max(1.0e-6) * dpi)).clamp(2.0_f64.powi(-8), 2.0_f64.powi(8))
}

pub fn zoom_camera_to_actual_size(camera: &mut Camera, rect: WorldRect, displayed_source_width: f64) {
    zoom_camera_to_actual_size_with_dpi(camera, rect, displayed_source_width, camera.dpi_scale);
}

/// Zooms to 100 % while keeping the world point under `anchor_px` (viewport CSS pixels) fixed,
/// so a double-click inspects the detail under the cursor instead of the photo centre.
///
/// The anchor is clamped to the photo rectangle: a double-click on the background around a
/// fitted photo still zooms on the nearest edge instead of on empty space. The centre is then
/// pulled back so the photo keeps covering the viewport whenever it is large enough to do so.
pub fn zoom_camera_to_actual_size_at(
    camera: &mut Camera,
    rect: WorldRect,
    displayed_source_width: f64,
    dpi_scale: f32,
    anchor_px: glam::Vec2,
) {
    let target_log2 = actual_size_zoom(rect.width(), displayed_source_width, dpi_scale).log2();
    let anchor_world = camera.screen_to_world(anchor_px);
    let anchor_world = glam::DVec2::new(
        anchor_world.x.clamp(rect.min_x, rect.max_x),
        anchor_world.y.clamp(rect.min_y, rect.max_y),
    );
    camera.log2_zoom = target_log2.clamp(-8.0, 8.0);
    let anchor_after = camera.screen_to_world(anchor_px);
    camera.world_center += anchor_world - anchor_after;
    let half_view = glam::DVec2::new(
        f64::from(camera.viewport_px.x) * 0.5,
        f64::from(camera.viewport_px.y) * 0.5,
    ) / camera.zoom();
    let rect_center = glam::DVec2::new(
        f64::midpoint(rect.min_x, rect.max_x),
        f64::midpoint(rect.min_y, rect.max_y),
    );
    let slack = glam::DVec2::new(
        rect.width().mul_add(0.5, -half_view.x),
        rect.height().mul_add(0.5, -half_view.y),
    );
    camera.world_center.x = if slack.x <= 0.0 {
        rect_center.x
    } else {
        camera
            .world_center
            .x
            .clamp(rect_center.x - slack.x, rect_center.x + slack.x)
    };
    camera.world_center.y = if slack.y <= 0.0 {
        rect_center.y
    } else {
        camera
            .world_center
            .y
            .clamp(rect_center.y - slack.y, rect_center.y + slack.y)
    };
}

/// Fits `rect` into the viewport with `margin_px`, then lowers the zoom to 100 % when `cap`
/// says the fitted photo would otherwise be enlarged beyond its source pixels.
///
/// The photo stays centred either way. A `None` cap is the plain fit.
pub fn fit_camera_to_world_rect(
    camera: &mut Camera,
    rect: WorldRect,
    margin_px: f32,
    cap: Option<ActualSizeCap>,
) {
    camera.fit_world_rect(rect, margin_px);
    let Some(cap) = cap else {
        return;
    };
    let dpi = if cap.css_pixels { 1.0 } else { camera.dpi_scale };
    let actual_log2 = actual_size_zoom(rect.width(), cap.displayed_source_width, dpi).log2();
    if actual_log2 < camera.log2_zoom {
        camera.log2_zoom = actual_log2;
    }
}

/// Covers the viewport, centred on the photo. Fill intentionally permits upscaling.
pub fn fill_camera_to_world_rect(camera: &mut Camera, rect: WorldRect) {
    let zoom = (f64::from(camera.viewport_px.x.max(1.0)) / rect.width().max(1.0))
        .max(f64::from(camera.viewport_px.y.max(1.0)) / rect.height().max(1.0))
        .clamp(2.0_f64.powi(-8), 2.0_f64.powi(8));
    let center = rect.center();
    camera.world_center = glam::DVec2::new(center[0], center[1]);
    camera.log2_zoom = zoom.log2();
}

/// Same as [`zoom_camera_to_actual_size`], with an explicit DPI used for the mapping.
pub fn zoom_camera_to_actual_size_with_dpi(
    camera: &mut Camera,
    rect: WorldRect,
    displayed_source_width: f64,
    dpi_scale: f32,
) {
    let center = rect.center();
    camera.world_center = glam::DVec2::new(center[0], center[1]);
    camera.log2_zoom = actual_size_zoom(rect.width(), displayed_source_width, dpi_scale).log2();
}

/// Remaps a camera onto the next photo while keeping log2 zoom and the normalized
/// world-center inside the previous image rectangle.
#[must_use]
pub fn keep_view_camera(previous: WorldRect, next: WorldRect, camera: Camera) -> Camera {
    let previous_width = previous.width().max(f64::EPSILON);
    let previous_height = previous.height().max(f64::EPSILON);
    let nx = ((camera.world_center.x - previous.min_x) / previous_width).clamp(0.0, 1.0);
    let ny = ((camera.world_center.y - previous.min_y) / previous_height).clamp(0.0, 1.0);
    Camera {
        world_center: glam::DVec2::new(
            nx.mul_add(next.width(), next.min_x),
            ny.mul_add(next.height(), next.min_y),
        ),
        log2_zoom: camera.log2_zoom,
        viewport_px: camera.viewport_px,
        dpi_scale: camera.dpi_scale,
    }
}

/// How close a live camera must stay to Ajuster / 100 % to still count as that mode.
pub const INSPECT_FOLLOW_LOG2: f64 = 0.04;

/// Zoom `apply_focus_inspect` would set for `action` on `rect`.
#[must_use]
pub fn inspect_action_log2_zoom(
    action: FocusInspectAction,
    mut camera: Camera,
    rect: WorldRect,
    margin_px: f32,
) -> Option<f64> {
    match action {
        FocusInspectAction::Fill => {
            fill_camera_to_world_rect(&mut camera, rect);
            Some(camera.log2_zoom)
        }
        FocusInspectAction::Fit { cap } => {
            fit_camera_to_world_rect(&mut camera, rect, margin_px, cap);
            Some(camera.log2_zoom)
        }
        FocusInspectAction::ActualSize {
            displayed_source_width,
        } => Some(actual_size_zoom(rect.width(), displayed_source_width, camera.dpi_scale).log2()),
        FocusInspectAction::CssActualSize {
            displayed_source_width,
        } => Some(actual_size_zoom(rect.width(), displayed_source_width, 1.0).log2()),
        FocusInspectAction::Keep => None,
    }
}

#[must_use]
pub fn camera_follows_inspect(camera: &Camera, target_log2: f64) -> bool {
    (camera.log2_zoom - target_log2).abs() <= INSPECT_FOLLOW_LOG2
}

/// Keeps the same CSS pixels per source pixel when the next photo has a different size.
///
/// Photo world rects are browse cells, so copying `log2_zoom` would blow a 3 MP frame up to
/// the on-screen size of a 24 MP neighbour. This remaps the scale instead.
#[must_use]
pub fn keep_view_source_scale(
    previous: WorldRect,
    next: WorldRect,
    camera: Camera,
    previous_source_width: f64,
    next_source_width: f64,
) -> Camera {
    let mut kept = keep_view_camera(previous, next, camera);
    let previous_scale = camera.zoom() * previous.width().max(f64::EPSILON) / previous_source_width.max(1.0);
    let next_zoom = (previous_scale * next_source_width.max(1.0) / next.width().max(f64::EPSILON))
        .clamp(2.0_f64.powi(-8), 2.0_f64.powi(8));
    kept.log2_zoom = next_zoom.log2();
    kept
}

#[must_use]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Longest edge to decode so Fit covers the physical pixels of the fitted image.
///
/// `margin_px` is the CSS margin kept on each side, the same value the camera fit uses.
/// Returns at least `min_edge`. Callers skip a second job when the result equals `min_edge`.
/// The result is already capped by the source long edge, so a fit that stops at 100 %
/// requests the same LOD as a plain fit.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_arguments,
    reason = "ceil'd physical pixels are a positive finite edge; Fit inputs are independent"
)]
pub fn focus_fit_display_lod(
    source_width: Option<u32>,
    source_height: Option<u32>,
    quarter_turns: u8,
    crop_rect: [f32; 4],
    crop_editing: bool,
    viewport_css_width: f32,
    viewport_css_height: f32,
    dpi_scale: f32,
    margin_px: f32,
    max_edge: u16,
    min_edge: u16,
) -> u16 {
    if viewport_css_width <= 0.0 || viewport_css_height <= 0.0 {
        return min_edge;
    }
    let dpi = f64::from(dpi_scale.max(0.25));
    let margin = f64::from(margin_px.max(0.0)) * 2.0;
    let available_width = (f64::from(viewport_css_width) - margin).max(1.0);
    let available_height = (f64::from(viewport_css_height) - margin).max(1.0);
    let max_edge = u32::from(max_edge.max(min_edge));
    let displayed = source_width
        .filter(|value| *value > 0)
        .zip(source_height.filter(|value| *value > 0))
        .map(|(width, height)| {
            displayed_source_pixels(width, height, quarter_turns, crop_rect, crop_editing)
        });
    let physical = displayed.map_or_else(
        || (available_width.max(available_height) * dpi).ceil(),
        |displayed| {
            let scale = (available_width / displayed[0]).min(available_height / displayed[1]);
            (displayed[0].max(displayed[1]) * scale * dpi).ceil()
        },
    );
    let source_cap = displayed.map_or_else(|| f64::from(max_edge), |size| size[0].max(size[1]).ceil());
    let mut lod = physical.min(source_cap).min(f64::from(max_edge)).max(1.0);
    if !lod.is_finite() {
        lod = f64::from(min_edge);
    }
    let lod = if lod >= f64::from(u32::MAX) {
        max_edge
    } else {
        lod as u32
    };
    u16::try_from(lod.max(u32::from(min_edge))).unwrap_or(min_edge)
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::{
        ActualSizeCap, FOCUS_FIT_MARGIN_PX, FocusFitPolicy, FocusInspectAction, FocusInspectKind,
        actual_size_zoom, camera_follows_inspect, displayed_source_pixels, ease_out_cubic,
        fill_camera_to_world_rect, fit_camera_to_world_rect, focus_fit_display_lod,
        focus_inspect_after_navigation, inspect_action_log2_zoom, keep_view_camera, keep_view_source_scale,
        resolve_focus_inspect, zoom_camera_to_actual_size, zoom_camera_to_actual_size_at,
        zoom_camera_to_actual_size_with_dpi,
    };
    use crate::{Camera, WorldRect};

    const FULL_CROP: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

    #[test]
    fn navigation_keeps_fill_but_resets_actual_size_without_keep_view() {
        assert_eq!(
            focus_inspect_after_navigation(FocusInspectKind::Fill, false),
            FocusInspectKind::Fill
        );
        assert_eq!(
            focus_inspect_after_navigation(FocusInspectKind::ActualSize, false),
            FocusInspectKind::Fit
        );
        assert_eq!(
            focus_inspect_after_navigation(FocusInspectKind::ActualSize, true),
            FocusInspectKind::ActualSize
        );
    }

    #[test]
    fn fill_covers_landscape_portrait_and_square_viewports_at_both_dpi_scales() {
        for dpi in [1.0, 2.0] {
            for size in [[400.0, 200.0], [200.0, 400.0], [300.0, 300.0]] {
                let rect = WorldRect::from_xywh(100.0, 50.0, size[0], size[1]);
                let mut camera = Camera::default();
                camera.resize(Vec2::new(1_200.0, 800.0), dpi);
                fill_camera_to_world_rect(&mut camera, rect);
                let displayed_width = rect.width() * camera.zoom();
                let displayed_height = rect.height() * camera.zoom();
                assert!(displayed_width >= 1_200.0 - 1.0e-8);
                assert!(displayed_height >= 800.0 - 1.0e-8);
                assert!(
                    (displayed_width - 1_200.0).abs() < 1.0e-8 || (displayed_height - 800.0).abs() < 1.0e-8
                );
                let center = rect.center();
                assert_eq!(camera.world_center, glam::DVec2::new(center[0], center[1]));
                let target = inspect_action_log2_zoom(FocusInspectAction::Fill, camera, rect, 16.0);
                assert_eq!(target, Some(camera.log2_zoom));
            }
        }
    }

    #[test]
    fn fill_is_independent_of_source_metadata_and_small_image_fit_cap() {
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::Fill,
                None,
                None,
                1,
                FULL_CROP,
                false,
                false,
                false
            ),
            FocusInspectAction::Fill
        );
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        fill_camera_to_world_rect(&mut camera, WorldRect::from_xywh(0.0, 0.0, 0.0, 0.0));
        assert!(camera.log2_zoom.is_finite());
        assert!(camera.zoom() <= 256.0);
    }

    #[test]
    fn default_fit_policy_keeps_a_small_margin_and_never_upscales() {
        let policy = FocusFitPolicy::default();
        assert!(!policy.upscale_small);
        assert!((policy.margin_px - super::FOCUS_FIT_MARGIN_PX).abs() < f32::EPSILON);
        assert!(policy.margin_px < 48.0);
    }

    #[test]
    fn fit_without_upscale_caps_a_small_photo_at_one_source_pixel_per_physical_pixel() {
        let action = resolve_focus_inspect(
            FocusInspectKind::Fit,
            Some(400),
            Some(300),
            0,
            FULL_CROP,
            false,
            false,
            false,
        );
        let cap = ActualSizeCap {
            displayed_source_width: 400.0,
            css_pixels: false,
        };
        assert_eq!(action, FocusInspectAction::Fit { cap: Some(cap) });

        let mut camera = Camera::default();
        camera.resize(glam::Vec2::new(2_000.0, 1_200.0), 2.0);
        let rect = WorldRect::from_xywh(0.0, 0.0, 1_024.0, 768.0);
        fit_camera_to_world_rect(&mut camera, rect, 16.0, Some(cap));
        let physical_width = rect.width() * camera.zoom() * f64::from(camera.dpi_scale);
        assert!(
            (physical_width - 400.0).abs() < 1.0e-6,
            "400 px source must stay at 400 physical px, got {physical_width}"
        );
        assert!((camera.world_center.x - 512.0).abs() < 1.0e-9);
        assert!((camera.world_center.y - 384.0).abs() < 1.0e-9);
    }

    #[test]
    fn fit_without_upscale_still_shrinks_a_large_photo_to_the_viewport() {
        let action = resolve_focus_inspect(
            FocusInspectKind::Fit,
            Some(6_000),
            Some(4_000),
            0,
            FULL_CROP,
            false,
            false,
            false,
        );
        let cap = ActualSizeCap {
            displayed_source_width: 6_000.0,
            css_pixels: false,
        };
        assert_eq!(action, FocusInspectAction::Fit { cap: Some(cap) });
        let cap = Some(cap);
        let mut capped = Camera::default();
        capped.resize(glam::Vec2::new(1_200.0, 800.0), 2.0);
        let rect = WorldRect::from_xywh(0.0, 0.0, 1_024.0, 682.0);
        fit_camera_to_world_rect(&mut capped, rect, 16.0, cap);
        let mut plain = capped;
        plain.fit_world_rect(rect, 16.0);
        assert!((capped.log2_zoom - plain.log2_zoom).abs() < 1.0e-12);
        let css_width = rect.width() * capped.zoom();
        assert!(css_width <= 1_200.0 - 32.0 + 1.0e-6);
    }

    #[test]
    fn fit_with_upscale_allowed_or_unknown_source_is_the_plain_fit() {
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::Fit,
                Some(400),
                Some(300),
                0,
                FULL_CROP,
                false,
                false,
                true
            ),
            FocusInspectAction::Fit { cap: None }
        );
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::Fit,
                None,
                None,
                0,
                FULL_CROP,
                false,
                false,
                false
            ),
            FocusInspectAction::Fit { cap: None }
        );
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::Fit,
                Some(0),
                Some(300),
                0,
                FULL_CROP,
                false,
                false,
                false
            ),
            FocusInspectAction::Fit { cap: None }
        );
    }

    #[test]
    fn fit_cap_honours_orientation_crop_and_vector_css_pixels() {
        let rotated = resolve_focus_inspect(
            FocusInspectKind::Fit,
            Some(4_000),
            Some(3_000),
            1,
            FULL_CROP,
            false,
            false,
            false,
        );
        assert_eq!(
            rotated,
            FocusInspectAction::Fit {
                cap: Some(ActualSizeCap {
                    displayed_source_width: 3_000.0,
                    css_pixels: false,
                }),
            }
        );
        let vector = resolve_focus_inspect(
            FocusInspectKind::Fit,
            Some(24),
            Some(24),
            0,
            FULL_CROP,
            false,
            true,
            false,
        );
        let cap = ActualSizeCap {
            displayed_source_width: 24.0,
            css_pixels: true,
        };
        assert_eq!(vector, FocusInspectAction::Fit { cap: Some(cap) });
        let mut camera = Camera::default();
        camera.resize(glam::Vec2::new(1_200.0, 800.0), 2.0);
        let rect = WorldRect::from_xywh(0.0, 0.0, 1_024.0, 1_024.0);
        fit_camera_to_world_rect(&mut camera, rect, 0.0, Some(cap));
        let css_width = rect.width() * camera.zoom();
        assert!(
            (css_width - 24.0).abs() < 1.0e-6,
            "24 px icon must stay 24 CSS px, got {css_width}"
        );
    }

    #[test]
    fn actual_size_at_cursor_keeps_the_pointed_detail_under_the_cursor() {
        let mut camera = Camera::default();
        camera.resize(glam::Vec2::new(1_200.0, 800.0), 2.0);
        // 6000×4000 photo fitted into the viewport: world rect 1000×666.67 centred on the origin.
        let rect = WorldRect::from_xywh(-500.0, -333.333_333, 1_000.0, 666.666_666);
        camera.fit_world_rect(rect, 0.0);
        let cursor = glam::Vec2::new(900.0, 200.0);
        let pointed = camera.screen_to_world(cursor);
        zoom_camera_to_actual_size_at(&mut camera, rect, 6_000.0, 2.0, cursor);
        let zoom = actual_size_zoom(rect.width(), 6_000.0, 2.0);
        assert!((camera.log2_zoom - zoom.log2()).abs() < 1.0e-9);
        let after = camera.screen_to_world(cursor);
        assert!(
            (after.x - pointed.x).abs() < 1.0e-6,
            "x drifted: {} vs {}",
            after.x,
            pointed.x
        );
        assert!(
            (after.y - pointed.y).abs() < 1.0e-6,
            "y drifted: {} vs {}",
            after.y,
            pointed.y
        );
        let bounds = camera.world_bounds();
        assert!(bounds.min_x >= rect.min_x - 1.0e-6 && bounds.max_x <= rect.max_x + 1.0e-6);
        assert!(bounds.min_y >= rect.min_y - 1.0e-6 && bounds.max_y <= rect.max_y + 1.0e-6);
    }

    #[test]
    fn actual_size_at_cursor_never_shows_background_when_the_photo_can_cover_the_viewport() {
        let mut camera = Camera::default();
        camera.resize(glam::Vec2::new(1_200.0, 800.0), 2.0);
        let rect = WorldRect::from_xywh(-500.0, -333.333_333, 1_000.0, 666.666_666);
        camera.fit_world_rect(rect, 0.0);
        // Double-click on the far corner of the photo: the view is pulled back inside the photo.
        zoom_camera_to_actual_size_at(&mut camera, rect, 6_000.0, 2.0, glam::Vec2::new(1_199.0, 799.0));
        let bounds = camera.world_bounds();
        assert!(bounds.max_x <= rect.max_x + 1.0e-6);
        assert!(bounds.max_y <= rect.max_y + 1.0e-6);
        // A double-click on the background around the photo still zooms on the photo edge.
        camera.fit_world_rect(rect, 200.0);
        zoom_camera_to_actual_size_at(&mut camera, rect, 6_000.0, 2.0, glam::Vec2::new(5.0, 400.0));
        let bounds = camera.world_bounds();
        assert!((bounds.min_x - rect.min_x).abs() < 1.0e-6);
    }

    #[test]
    fn actual_size_at_cursor_centres_a_photo_smaller_than_the_viewport() {
        let mut camera = Camera::default();
        camera.resize(glam::Vec2::new(1_200.0, 800.0), 2.0);
        let rect = WorldRect::from_xywh(0.0, 0.0, 100.0, 50.0);
        camera.fit_world_rect(rect, 0.0);
        zoom_camera_to_actual_size_at(&mut camera, rect, 400.0, 2.0, glam::Vec2::new(10.0, 10.0));
        assert!((camera.world_center.x - 50.0).abs() < 1.0e-9);
        assert!((camera.world_center.y - 25.0).abs() < 1.0e-9);
    }

    #[test]
    fn fit_display_lod_uses_the_requested_margin() {
        let with_margin = focus_fit_display_lod(
            Some(4_000),
            Some(3_000),
            0,
            FULL_CROP,
            false,
            1_800.0,
            1_200.0,
            2.0,
            48.0,
            4_096,
            160,
        );
        let immersive = focus_fit_display_lod(
            Some(4_000),
            Some(3_000),
            0,
            FULL_CROP,
            false,
            1_800.0,
            1_200.0,
            2.0,
            0.0,
            4_096,
            160,
        );
        assert_eq!(with_margin, 2_944);
        assert_eq!(immersive, 3_200);
        let small = focus_fit_display_lod(
            Some(400),
            Some(300),
            0,
            FULL_CROP,
            false,
            1_800.0,
            1_200.0,
            2.0,
            0.0,
            4_096,
            160,
        );
        assert_eq!(
            small, 400,
            "a small source is never decoded beyond its own pixels"
        );
    }

    #[test]
    #[allow(
        clippy::float_cmp,
        reason = "uncropped extents copy integer pixel dimensions into f64; equality is the contract, not an approximation"
    )]
    fn displayed_source_pixels_honor_orientation_and_crop() {
        assert_eq!(
            displayed_source_pixels(4_000, 3_000, 0, [0.0, 0.0, 1.0, 1.0], false),
            [4_000.0, 3_000.0]
        );
        assert_eq!(
            displayed_source_pixels(4_000, 3_000, 1, [0.0, 0.0, 1.0, 1.0], false),
            [3_000.0, 4_000.0]
        );
        let cropped = displayed_source_pixels(4_000, 3_000, 0, [0.25, 0.0, 0.5, 1.0], false);
        assert!((cropped[0] - 2_000.0).abs() < 1.0e-6);
        assert!((cropped[1] - 3_000.0).abs() < 1.0e-6);
        assert_eq!(
            displayed_source_pixels(4_000, 3_000, 0, [0.25, 0.0, 0.5, 1.0], true),
            [4_000.0, 3_000.0]
        );
        assert_eq!(FocusInspectKind::Fit, FocusInspectKind::Fit);
    }

    #[test]
    fn actual_size_maps_one_source_pixel_to_one_physical_pixel_on_retina() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        let rect = WorldRect::from_xywh(-50.0, -25.0, 100.0, 50.0);
        zoom_camera_to_actual_size(&mut camera, rect, 200.0);

        let zoom = actual_size_zoom(100.0, 200.0, 2.0);
        assert!((zoom - 1.0).abs() < 1.0e-9);
        let physical_width = rect.width() * camera.zoom() * f64::from(camera.dpi_scale);
        assert!((physical_width - 200.0).abs() < 1.0e-6);
        assert!((camera.world_center.x).abs() < 1.0e-9);
        assert!((camera.world_center.y).abs() < 1.0e-9);
    }

    #[test]
    fn eight_by_eight_checkerboard_on_retina_maps_one_source_pixel_to_one_physical_pixel() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(640.0, 480.0), 2.0);
        let rect = WorldRect::from_xywh(0.0, 0.0, 8.0, 8.0);
        let source = displayed_source_pixels(8, 8, 0, [0.0, 0.0, 1.0, 1.0], false);
        zoom_camera_to_actual_size(&mut camera, rect, source[0]);

        let physical_width = rect.width() * camera.zoom() * f64::from(camera.dpi_scale);
        let physical_height = rect.height() * camera.zoom() * f64::from(camera.dpi_scale);
        assert!((physical_width - 8.0).abs() < 1.0e-6);
        assert!((physical_height - 8.0).abs() < 1.0e-6);
    }

    #[test]
    fn repeating_actual_size_after_a_scene_refresh_does_not_change_zoom() {
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        let rect = WorldRect::from_xywh(-80.0, -40.0, 160.0, 80.0);
        zoom_camera_to_actual_size(&mut camera, rect, 320.0);
        let zoom = camera.log2_zoom;
        let center = camera.world_center;
        zoom_camera_to_actual_size(&mut camera, rect, 320.0);
        assert!((camera.log2_zoom - zoom).abs() < 1.0e-12);
        assert!((camera.world_center.x - center.x).abs() < 1.0e-12);
        assert!((camera.world_center.y - center.y).abs() < 1.0e-12);
    }

    #[test]
    fn ease_out_cubic_starts_and_ends_on_the_unit_interval() {
        assert!((ease_out_cubic(0.0) - 0.0).abs() < 1.0e-6);
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1.0e-6);
        assert!(ease_out_cubic(0.5) > 0.5);
    }

    #[test]
    fn actual_size_without_source_pixels_keeps_the_current_camera() {
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::ActualSize,
                None,
                None,
                0,
                [0.0, 0.0, 1.0, 1.0],
                false,
                false,
                true,
            ),
            FocusInspectAction::Keep
        );
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::ActualSize,
                Some(0),
                Some(4_000),
                0,
                [0.0, 0.0, 1.0, 1.0],
                false,
                false,
                true,
            ),
            FocusInspectAction::Keep
        );
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::Fit,
                None,
                None,
                0,
                [0.0, 0.0, 1.0, 1.0],
                false,
                false,
                true,
            ),
            FocusInspectAction::Fit { cap: None }
        );
    }

    #[test]
    fn actual_size_uses_oriented_display_pixels_when_known() {
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::ActualSize,
                Some(4_000),
                Some(3_000),
                0,
                [0.0, 0.0, 1.0, 1.0],
                false,
                false,
                true,
            ),
            FocusInspectAction::ActualSize {
                displayed_source_width: 4_000.0
            }
        );
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::ActualSize,
                Some(4_000),
                Some(3_000),
                1,
                [0.0, 0.0, 1.0, 1.0],
                false,
                false,
                true,
            ),
            FocusInspectAction::ActualSize {
                displayed_source_width: 3_000.0
            }
        );
    }

    #[test]
    fn vector_actual_size_maps_one_design_pixel_to_one_css_pixel_on_retina() {
        assert_eq!(
            resolve_focus_inspect(
                FocusInspectKind::ActualSize,
                Some(24),
                Some(24),
                0,
                [0.0, 0.0, 1.0, 1.0],
                false,
                true,
                true,
            ),
            FocusInspectAction::CssActualSize {
                displayed_source_width: 24.0
            }
        );
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_200.0, 800.0), 2.0);
        let rect = WorldRect::from_xywh(-12.0, -12.0, 24.0, 24.0);
        zoom_camera_to_actual_size_with_dpi(&mut camera, rect, 24.0, 1.0);
        let css_width = rect.width() * camera.zoom();
        let physical_width = css_width * f64::from(camera.dpi_scale);
        assert!((css_width - 24.0).abs() < 1.0e-6);
        assert!((physical_width - 48.0).abs() < 1.0e-6);
    }

    #[test]
    fn fit_display_lod_matches_fitted_physical_pixels_instead_of_the_4096_cap() {
        let crop = [0.0, 0.0, 1.0, 1.0];
        assert_eq!(
            focus_fit_display_lod(
                Some(4_000),
                Some(3_000),
                0,
                crop,
                false,
                1_800.0,
                1_200.0,
                2.0,
                48.0,
                4_096,
                160,
            ),
            2_944
        );
        assert_eq!(
            focus_fit_display_lod(
                Some(4_000),
                Some(3_000),
                0,
                crop,
                false,
                800.0,
                600.0,
                1.0,
                48.0,
                4_096,
                160,
            ),
            672
        );
        assert_eq!(
            focus_fit_display_lod(
                None, None, 0, crop, false, 1_800.0, 1_200.0, 2.0, 48.0, 4_096, 160
            ),
            3_408
        );
        assert_eq!(
            focus_fit_display_lod(
                Some(4_000),
                Some(3_000),
                0,
                crop,
                false,
                0.0,
                0.0,
                2.0,
                48.0,
                4_096,
                160,
            ),
            160
        );
    }

    #[test]
    fn keep_view_camera_preserves_zoom_and_normalized_center() {
        let previous = WorldRect::from_xywh(0.0, 0.0, 100.0, 50.0);
        let next = WorldRect::from_xywh(200.0, 80.0, 400.0, 200.0);
        let mut camera = Camera {
            world_center: glam::DVec2::new(25.0, 40.0),
            log2_zoom: 1.5,
            ..Camera::default()
        };
        camera.resize(Vec2::new(1280.0, 800.0), 2.0);
        let kept = keep_view_camera(previous, next, camera);
        assert!((kept.log2_zoom - 1.5).abs() < 1.0e-12);
        assert!((kept.world_center.x - 300.0).abs() < 1.0e-9);
        assert!((kept.world_center.y - 240.0).abs() < 1.0e-9);
        assert_eq!(kept.viewport_px, camera.viewport_px);
        assert!((kept.dpi_scale - 2.0).abs() < 1.0e-6);
    }

    #[test]
    fn keep_view_camera_clamps_centers_outside_the_previous_rect() {
        let previous = WorldRect::from_xywh(0.0, 0.0, 10.0, 10.0);
        let next = WorldRect::from_xywh(0.0, 0.0, 20.0, 40.0);
        let camera = Camera {
            world_center: glam::DVec2::new(-4.0, 30.0),
            ..Camera::default()
        };
        let kept = keep_view_camera(previous, next, camera);
        assert!((kept.world_center.x).abs() < 1.0e-9);
        assert!((kept.world_center.y - 40.0).abs() < 1.0e-9);
    }

    #[test]
    fn inspect_action_log2_zoom_caps_fit_on_a_small_photo() {
        let rect = WorldRect::from_xywh(0.0, 0.0, 160.0, 90.0);
        let mut camera = Camera::default();
        camera.resize(Vec2::new(1_280.0, 800.0), 2.0);
        let uncapped = inspect_action_log2_zoom(
            FocusInspectAction::Fit { cap: None },
            camera,
            rect,
            FOCUS_FIT_MARGIN_PX,
        );
        let capped = inspect_action_log2_zoom(
            FocusInspectAction::Fit {
                cap: Some(ActualSizeCap {
                    displayed_source_width: 400.0,
                    css_pixels: false,
                }),
            },
            camera,
            rect,
            FOCUS_FIT_MARGIN_PX,
        );
        assert!(matches!((uncapped, capped), (Some(_), Some(_))));
        let (Some(uncapped), Some(capped)) = (uncapped, capped) else {
            return;
        };
        assert!(capped < uncapped);
        assert!(camera_follows_inspect(
            &Camera {
                log2_zoom: capped,
                ..camera
            },
            capped
        ));
        assert!(!camera_follows_inspect(
            &Camera {
                log2_zoom: capped + 0.2,
                ..camera
            },
            capped
        ));
    }

    #[test]
    fn keep_view_source_scale_preserves_css_pixels_per_source_pixel() {
        let previous = WorldRect::from_xywh(0.0, 0.0, 160.0, 90.0);
        let next = WorldRect::from_xywh(200.0, 0.0, 160.0, 90.0);
        let mut camera = Camera {
            world_center: glam::DVec2::new(80.0, 45.0),
            log2_zoom: 1.0,
            ..Camera::default()
        };
        camera.resize(Vec2::new(1_280.0, 800.0), 2.0);
        let kept = keep_view_source_scale(previous, next, camera, 4_000.0, 1_000.0);
        let previous_scale = camera.zoom() * previous.width() / 4_000.0;
        let next_scale = kept.zoom() * next.width() / 1_000.0;
        assert!((next_scale - previous_scale).abs() < 1.0e-9);
        assert!((kept.log2_zoom - (camera.log2_zoom - 2.0)).abs() < 1.0e-9);
        assert!((kept.world_center.x - 280.0).abs() < 1.0e-9);
    }
}
