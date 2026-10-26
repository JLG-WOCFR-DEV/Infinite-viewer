//! World-space marquee geometry. Pointer transport never computes selection bounds.
use glam::{DVec2, Vec2};

#[derive(Clone, Copy, Debug)]
pub struct SelectionMarquee {
    start_px: Vec2,
    start_world: DVec2,
    current_world: DVec2,
    active: bool,
}

impl SelectionMarquee {
    #[must_use]
    pub fn new(start_px: Vec2, start_world: DVec2) -> Option<Self> {
        (start_px.is_finite() && valid_world(start_world)).then_some(Self {
            start_px,
            start_world,
            current_world: start_world,
            active: false,
        })
    }

    /// Invalid updates preserve the previous geometry. Activation stays latched until cancellation.
    pub fn update(&mut self, point_px: Vec2, point_world: DVec2) -> bool {
        if !point_px.is_finite() || !valid_world(point_world) {
            return false;
        }
        self.current_world = point_world;
        self.active |= point_px.distance(self.start_px) >= 4.0;
        true
    }

    #[must_use]
    pub fn bounds(self) -> Option<[f64; 4]> {
        self.active.then(|| {
            let min = self.start_world.min(self.current_world);
            let max = self.start_world.max(self.current_world);
            [min.x, min.y, max.x, max.y]
        })
    }
}

fn valid_world(point: DVec2) -> bool {
    point.is_finite() && point.abs().max_element() <= 1.0e15
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marquee_threshold_is_in_css_pixels_and_direction_is_normalized() -> Result<(), String> {
        let anchor = DVec2::new(900_000_000.125, -900_000_000.125);
        let mut selection = SelectionMarquee::new(Vec2::splat(20.0), anchor).ok_or("geometry")?;
        assert!(selection.update(Vec2::new(22.0, 22.0), anchor + DVec2::splat(100.0)));
        assert!(selection.bounds().is_none());
        let end = anchor + DVec2::new(-0.125, 0.25);
        assert!(selection.update(Vec2::new(16.0, 20.0), end));
        assert_eq!(selection.bounds(), Some([end.x, anchor.y, anchor.x, end.y]));
        assert!(selection.update(Vec2::splat(20.0), anchor));
        assert_eq!(selection.bounds(), Some([anchor.x, anchor.y, anchor.x, anchor.y]));
        Ok(())
    }

    #[test]
    fn marquee_rejects_invalid_points_without_changing_the_last_valid_bounds() -> Result<(), String> {
        assert!(SelectionMarquee::new(Vec2::splat(f32::NAN), DVec2::ZERO).is_none());
        assert!(SelectionMarquee::new(Vec2::ZERO, DVec2::splat(1.0e16)).is_none());
        let mut selection = SelectionMarquee::new(Vec2::ZERO, DVec2::ZERO).ok_or("geometry")?;
        assert!(selection.update(Vec2::splat(-20.0), DVec2::new(-10.0, 10.0)));
        let before = selection.bounds();
        assert!(!selection.update(Vec2::splat(f32::INFINITY), DVec2::ONE));
        assert!(!selection.update(Vec2::ONE, DVec2::splat(f64::NAN)));
        assert!(!selection.update(Vec2::ONE, DVec2::splat(1.0e16)));
        assert_eq!(selection.bounds(), before);
        Ok(())
    }
}
