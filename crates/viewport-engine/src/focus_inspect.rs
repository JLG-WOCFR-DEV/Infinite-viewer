use crate::{Camera, WorldRect};

pub const FOCUS_FIT_MARGIN_PX: f32 = 48.0;
pub const FOCUS_TRANSITION_SECONDS: f32 = 0.28;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusInspectKind {
    Fit,
    ActualSize,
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
    let center = rect.center();
    camera.world_center = glam::DVec2::new(center[0], center[1]);
    camera.log2_zoom = actual_size_zoom(rect.width(), displayed_source_width, camera.dpi_scale).log2();
}

#[must_use]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::{
        FocusInspectKind, actual_size_zoom, displayed_source_pixels, ease_out_cubic,
        zoom_camera_to_actual_size,
    };
    use crate::{Camera, WorldRect};

    #[test]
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
}
