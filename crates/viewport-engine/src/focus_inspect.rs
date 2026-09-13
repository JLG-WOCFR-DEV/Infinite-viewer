use crate::{Camera, WorldRect};

pub const FOCUS_FIT_MARGIN_PX: f32 = 48.0;
pub const FOCUS_TRANSITION_SECONDS: f32 = 0.28;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusInspectKind {
    Fit,
    ActualSize,
}

/// Camera action for Focus inspect.
///
/// Missing source pixels must not refit: that collapse is what made 100 % look
/// like the photo vanished. Vector sources use CSS pixels so a 24 px icon does
/// not shrink to 12 CSS px on Retina, and a mockup's 100 % matches its design size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FocusInspectAction {
    Fit,
    ActualSize { displayed_source_width: f64 },
    CssActualSize { displayed_source_width: f64 },
    Keep,
}

/// Resolves Ajuster / 100 % from known displayed source pixels.
///
/// `source_width`/`source_height` are oriented display pixels. Zero or missing
/// sizes keep the current camera rather than fitting to a degenerate viewport.
/// `vector` maps one design pixel to one CSS pixel instead of one physical pixel.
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
) -> FocusInspectAction {
    match kind {
        FocusInspectKind::Fit => FocusInspectAction::Fit,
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
        world_center: glam::DVec2::new(next.min_x + nx * next.width(), next.min_y + ny * next.height()),
        log2_zoom: camera.log2_zoom,
        viewport_px: camera.viewport_px,
        dpi_scale: camera.dpi_scale,
    }
}

#[must_use]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Longest edge to decode so Fit covers the physical pixels of the fitted image.
///
/// Returns at least `min_edge`. Callers skip a second job when the result equals `min_edge`.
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
    max_edge: u16,
    min_edge: u16,
) -> u16 {
    if viewport_css_width <= 0.0 || viewport_css_height <= 0.0 {
        return min_edge;
    }
    let dpi = f64::from(dpi_scale.max(0.25));
    let margin = f64::from(FOCUS_FIT_MARGIN_PX.max(0.0)) * 2.0;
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
        FocusInspectAction, FocusInspectKind, actual_size_zoom, displayed_source_pixels, ease_out_cubic,
        focus_fit_display_lod, keep_view_camera, resolve_focus_inspect, zoom_camera_to_actual_size,
        zoom_camera_to_actual_size_with_dpi,
    };
    use crate::{Camera, WorldRect};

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
                false
            ),
            FocusInspectAction::Fit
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
                4_096,
                160,
            ),
            672
        );
        assert_eq!(
            focus_fit_display_lod(None, None, 0, crop, false, 1_800.0, 1_200.0, 2.0, 4_096, 160),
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
}
