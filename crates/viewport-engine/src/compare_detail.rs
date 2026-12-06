//! Shared compare framing. One normalized window is applied to every compared
//! image, so a wide photo and a tall photo show the same relative detail.
//! Unlinking returns each image to its full displayed crop and leaves board
//! zoom to the camera.

/// Smallest zoom. `1` shows the whole displayed image inside its cell.
pub const COMPARE_DETAIL_MIN_SCALE: f32 = 1.0;
/// Largest shared zoom, sixteen times the fitted cell.
pub const COMPARE_DETAIL_MAX_SCALE: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompareDetail {
    pub linked: bool,
    /// Center of the visible window in displayed-image space. Each axis is `0..=1`.
    pub center: [f32; 2],
    /// `1` shows the whole displayed image. Larger values zoom into it.
    pub scale: f32,
}

impl Default for CompareDetail {
    fn default() -> Self {
        Self {
            linked: true,
            center: [0.5, 0.5],
            scale: COMPARE_DETAIL_MIN_SCALE,
        }
    }
}

impl CompareDetail {
    /// Normalized window `[x, y, width, height]` inside the displayed image.
    /// An unlinked compare, or a zoom of 1, is the full image.
    #[must_use]
    pub fn window(self) -> [f32; 4] {
        if !self.linked || self.scale <= COMPARE_DETAIL_MIN_SCALE + 1.0e-4 {
            return [0.0, 0.0, 1.0, 1.0];
        }
        let scale = self
            .scale
            .clamp(COMPARE_DETAIL_MIN_SCALE, COMPARE_DETAIL_MAX_SCALE);
        let size = 1.0 / scale;
        let origin_x = size.mul_add(-0.5, self.center[0]).clamp(0.0, 1.0 - size);
        let origin_y = size.mul_add(-0.5, self.center[1]).clamp(0.0, 1.0 - size);
        [origin_x, origin_y, size, size]
    }
}

/// Composes the shared window into an image's own displayed crop.
/// A full window returns `crop` unchanged.
#[must_use]
pub fn compare_displayed_crop(crop: [f32; 4], detail: CompareDetail) -> [f32; 4] {
    let window = detail.window();
    if window[0].abs() <= f32::EPSILON
        && window[1].abs() <= f32::EPSILON
        && (window[2] - 1.0).abs() <= 1.0e-5
        && (window[3] - 1.0).abs() <= 1.0e-5
    {
        return crop;
    }
    let width = (crop[2] * window[2]).clamp(0.000_1, crop[2].max(0.000_1));
    let height = (crop[3] * window[3]).clamp(0.000_1, crop[3].max(0.000_1));
    let x = window[0]
        .mul_add(crop[2], crop[0])
        .clamp(crop[0], crop[0] + crop[2] - width);
    let y = window[1]
        .mul_add(crop[3], crop[1])
        .clamp(crop[1], crop[1] + crop[3] - height);
    [x, y, width, height]
}

/// Zooms around a point in the visible cell. `anchor` is `0..=1` across that
/// cell, and the image point under it stays under it.
#[must_use]
pub fn zoom_compare_detail(detail: CompareDetail, anchor: [f32; 2], delta_log2: f64) -> CompareDetail {
    if !detail.linked || !delta_log2.is_finite() || delta_log2 == 0.0 {
        return detail;
    }
    let factor = delta_log2.exp2();
    if !factor.is_finite() || factor <= 0.0 {
        return detail;
    }
    let window = detail.window();
    let anchor_x = anchor[0].clamp(0.0, 1.0);
    let anchor_y = anchor[1].clamp(0.0, 1.0);
    let image_x = f64::from(anchor_x).mul_add(f64::from(window[2]), f64::from(window[0]));
    let image_y = f64::from(anchor_y).mul_add(f64::from(window[3]), f64::from(window[1]));
    let next_scale = (f64::from(detail.scale) * factor).clamp(
        f64::from(COMPARE_DETAIL_MIN_SCALE),
        f64::from(COMPARE_DETAIL_MAX_SCALE),
    );
    if next_scale <= f64::from(COMPARE_DETAIL_MIN_SCALE) + 1.0e-4 {
        return CompareDetail {
            scale: COMPARE_DETAIL_MIN_SCALE,
            center: [0.5, 0.5],
            ..detail
        };
    }
    let size = 1.0 / next_scale;
    let half = size * 0.5;
    let center_x = (0.5 - f64::from(anchor_x))
        .mul_add(size, image_x)
        .clamp(half, 1.0 - half);
    let center_y = (0.5 - f64::from(anchor_y))
        .mul_add(size, image_y)
        .clamp(half, 1.0 - half);
    CompareDetail {
        linked: true,
        center: [f32_from_unit(center_x), f32_from_unit(center_y)],
        scale: f32_from_unit(next_scale),
    }
}

/// Moves the window by a displayed-image fraction. Positive axes move the view
/// toward the bottom-right of the image.
#[must_use]
pub fn pan_compare_detail(detail: CompareDetail, delta: [f32; 2]) -> CompareDetail {
    if !detail.linked || detail.scale <= COMPARE_DETAIL_MIN_SCALE + 1.0e-4 {
        return detail;
    }
    if !delta[0].is_finite() || !delta[1].is_finite() {
        return detail;
    }
    let size = 1.0
        / detail
            .scale
            .clamp(COMPARE_DETAIL_MIN_SCALE, COMPARE_DETAIL_MAX_SCALE);
    let half = size * 0.5;
    CompareDetail {
        center: [
            (detail.center[0] + delta[0]).clamp(half, 1.0 - half),
            (detail.center[1] + delta[1]).clamp(half, 1.0 - half),
        ],
        ..detail
    }
}

/// Converts a pointer drag, in viewport pixels, into a displayed-image pan.
///
/// The image follows the pointer: dragging right reveals what was on the left.
/// One cell-width of drag moves the window by the fraction currently visible.
#[must_use]
pub fn compare_pan_image_delta(
    screen_delta_px: [f32; 2],
    zoom: f64,
    cell_world_size: [f64; 2],
    scale: f32,
) -> [f32; 2] {
    if !zoom.is_finite()
        || zoom <= f64::EPSILON
        || cell_world_size[0] <= f64::EPSILON
        || cell_world_size[1] <= f64::EPSILON
        || !screen_delta_px[0].is_finite()
        || !screen_delta_px[1].is_finite()
    {
        return [0.0, 0.0];
    }
    let scale = f64::from(scale.clamp(COMPARE_DETAIL_MIN_SCALE, COMPARE_DETAIL_MAX_SCALE));
    let dx = f64::from(screen_delta_px[0]) / zoom / cell_world_size[0] / scale;
    let dy = f64::from(screen_delta_px[1]) / zoom / cell_world_size[1] / scale;
    [-f32_from_unit(dx), -f32_from_unit(dy)]
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "compare zoom and pan stay inside the unit interval or the 1..=16 scale, both exact in f32"
)]
const fn f32_from_unit(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "these assertions lock exact identity windows, not measured error"
)]
mod tests {
    use super::{
        CompareDetail, compare_displayed_crop, compare_pan_image_delta, pan_compare_detail,
        zoom_compare_detail,
    };

    fn relative_to_crop(composed: [f32; 4], crop: [f32; 4]) -> [f32; 4] {
        [
            (composed[0] - crop[0]) / crop[2],
            (composed[1] - crop[1]) / crop[3],
            composed[2] / crop[2],
            composed[3] / crop[3],
        ]
    }

    fn assert_close(actual: [f32; 4], expected: [f32; 4]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!((actual - expected).abs() < 1.0e-4, "{actual} != {expected}");
        }
    }

    #[test]
    fn linked_zoom_covers_the_same_relative_region_of_different_crops() {
        let detail = zoom_compare_detail(CompareDetail::default(), [0.5, 0.5], 1.0);
        let wide = [0.0, 0.25, 1.0, 0.5];
        let tall = [0.1, 0.0, 0.8, 1.0];
        let wide_crop = compare_displayed_crop(wide, detail);
        let tall_crop = compare_displayed_crop(tall, detail);
        let expected = [0.25, 0.25, 0.5, 0.5];
        assert_close(relative_to_crop(wide_crop, wide), expected);
        assert_close(relative_to_crop(tall_crop, tall), expected);
    }

    #[test]
    fn unlinked_detail_keeps_each_crop_intact() {
        let detail = CompareDetail {
            linked: false,
            scale: 8.0,
            center: [0.2, 0.8],
        };
        let crop = [0.2, 0.1, 0.5, 0.7];
        assert_eq!(detail.window(), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(compare_displayed_crop(crop, detail), crop);
    }

    #[test]
    fn zoom_keeps_the_point_under_the_anchor() {
        let zoomed = zoom_compare_detail(CompareDetail::default(), [0.25, 0.75], 1.0);
        let window = zoomed.window();
        let image = [0.25_f32, 0.75];
        let nx = (image[0] - window[0]) / window[2];
        let ny = (image[1] - window[1]) / window[3];
        assert!((nx - 0.25).abs() < 1.0e-4);
        assert!((ny - 0.75).abs() < 1.0e-4);
        assert!(window[0] >= -1.0e-5 && window[1] >= -1.0e-5);
        assert!(window[0] + window[2] <= 1.0 + 1.0e-5);
        assert!(window[1] + window[3] <= 1.0 + 1.0e-5);
    }

    #[test]
    fn zoom_out_returns_to_the_whole_image() {
        let zoomed = zoom_compare_detail(CompareDetail::default(), [0.2, 0.2], 1.0);
        let restored = zoom_compare_detail(zoomed, [0.2, 0.2], -1.0);
        assert_eq!(restored.scale, 1.0);
        assert_eq!(restored.center, [0.5, 0.5]);
        assert_eq!(restored.window(), [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn pan_follows_the_cell_and_stops_at_the_edge() {
        let zoomed = zoom_compare_detail(CompareDetail::default(), [0.5, 0.5], 1.0);
        let delta = compare_pan_image_delta([200.0, 0.0], 2.0, [100.0, 80.0], zoomed.scale);
        assert!((delta[0] + 0.5).abs() < 1.0e-4, "{delta:?}");
        let panned = pan_compare_detail(zoomed, delta);
        assert!((panned.center[0] - 0.25).abs() < 1.0e-4);
        let pushed = pan_compare_detail(panned, [-1.0, 0.0]);
        assert!((pushed.center[0] - 0.25).abs() < 1.0e-4);
    }

    #[test]
    fn pan_at_actual_fit_does_not_move() {
        let detail = CompareDetail::default();
        assert_eq!(pan_compare_detail(detail, [0.2, -0.2]).center, detail.center);
    }
}
