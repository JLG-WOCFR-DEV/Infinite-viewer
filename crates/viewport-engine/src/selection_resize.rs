//! Proportional corner manipulation in world coordinates; no UI layout or IPC ownership.
use glam::DVec2;
#[derive(Clone, Copy, Debug)]
pub struct SelectionResize {
    pub anchor: DVec2,
    diagonal: DVec2,
    start: DVec2,
}
impl SelectionResize {
    #[must_use]
    pub fn new(bounds: [f64; 4], corner: usize, start: DVec2) -> Option<Self> {
        if corner > 3
            || !bounds.iter().all(|v| v.is_finite())
            || !start.is_finite()
            || bounds[0] >= bounds[2]
            || bounds[1] >= bounds[3]
        {
            return None;
        }
        let corners = Self::corners(bounds);
        let opposite = [3, 2, 1, 0][corner];
        let anchor = DVec2::from_array(corners[opposite]);
        let diagonal = DVec2::from_array(corners[corner]) - anchor;
        Some(Self {
            anchor,
            diagonal,
            start,
        })
    }
    #[must_use]
    pub const fn corners(bounds: [f64; 4]) -> [[f64; 2]; 4] {
        [
            [bounds[0], bounds[1]],
            [bounds[2], bounds[1]],
            [bounds[0], bounds[3]],
            [bounds[2], bounds[3]],
        ]
    }
    /// Keeps separate grab targets for very thin, globally selected compositions.
    #[must_use]
    pub fn display_corners(bounds: [f64; 4], zoom: f64) -> [[f64; 2]; 4] {
        let extra_x = (24.0 / zoom - (bounds[2] - bounds[0])).max(0.0) * 0.5;
        let extra_y = (24.0 / zoom - (bounds[3] - bounds[1])).max(0.0) * 0.5;
        Self::corners([
            bounds[0] - extra_x,
            bounds[1] - extra_y,
            bounds[2] + extra_x,
            bounds[3] + extra_y,
        ])
    }
    #[must_use]
    pub fn factor(self, point: DVec2) -> Option<f64> {
        if !point.is_finite() {
            return None;
        }
        let factor = 1.0 + (point - self.start).dot(self.diagonal) / self.diagonal.length_squared();
        factor.is_finite().then(|| factor.clamp(1.0e-6, 1.0e6))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thin_selection_grips_have_separate_targets_without_changing_the_world_anchor() -> Result<(), String> {
        let bounds = [0.0, 0.0, 900_000_000.0, 10.0];
        let zoom = 1.0e-6;
        let corners = SelectionResize::display_corners(bounds, zoom);
        assert!((corners[3][1] - corners[0][1]).mul_add(zoom, -24.0).abs() < 1.0e-9);
        let start = DVec2::from_array(corners[3]);
        let grip = SelectionResize::new(bounds, 3, start).ok_or("missing grip")?;
        assert_eq!(
            grip.anchor.to_array().map(f64::to_bits),
            [0.0_f64; 2].map(f64::to_bits)
        );
        assert_eq!(grip.factor(start).map(f64::to_bits), Some(1.0_f64.to_bits()));
        Ok(())
    }
    #[test]
    fn all_corners_pin_opposite_corner_and_preserve_the_grab_offset() -> Result<(), String> {
        let bounds = [900_000_000.125, 20.25, 900_000_200.125, 120.25];
        for (index, corner) in SelectionResize::corners(bounds).into_iter().enumerate() {
            let start = DVec2::from_array(corner) + DVec2::new(2.0, -1.0);
            let grip = SelectionResize::new(bounds, index, start).ok_or("valid grip missing")?;
            assert_eq!(grip.factor(start).map(f64::to_bits), Some(1.0_f64.to_bits()));
            assert_eq!(
                grip.factor(start + grip.diagonal * 0.5).map(f64::to_bits),
                Some(1.5_f64.to_bits())
            );
            assert_eq!(
                grip.factor(start - grip.diagonal * 2.0).map(f64::to_bits),
                Some(1.0e-6_f64.to_bits())
            );
            assert!(grip.factor(DVec2::splat(f64::NAN)).is_none());
        }
        assert!(SelectionResize::new([0.0, 0.0, 0.0, 10.0], 0, DVec2::ZERO).is_none());
        assert!(SelectionResize::new(bounds, 4, DVec2::ZERO).is_none());
        Ok(())
    }
}
