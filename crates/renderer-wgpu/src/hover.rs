//! Hover lift of a single tile, timed for the GPU.
//!
//! The shader evaluates both curves from start times in the camera uniform,
//! so a hover costs one uniform write per frame and never touches instances.
//! Values follow the Presse motion guide: about 150 ms in, a faster exit, and
//! a 2 px lift with a deeper shadow.

/// Rise rate (1/s): 95% in about 150 ms.
pub const HOVER_RISE_RATE: f32 = 20.0;
/// Fall rate (1/s): the exit is shorter than the entry, 95% in about 100 ms.
pub const HOVER_FALL_RATE: f32 = 30.0;
/// Lift of a hovered tile, in logical pixels.
pub const HOVER_LIFT_PX: f32 = 2.0;
const HOVER_SETTLED: f32 = 0.004;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HoverState {
    current: Option<u128>,
    current_since: f32,
    previous: Option<u128>,
    previous_since: f32,
    previous_level: f32,
}

impl HoverState {
    #[must_use]
    pub const fn current(&self) -> Option<u128> {
        self.current
    }

    #[must_use]
    pub const fn current_since(&self) -> f32 {
        self.current_since
    }

    #[must_use]
    pub const fn previous(&self) -> Option<u128> {
        self.previous
    }

    #[must_use]
    pub const fn previous_since(&self) -> f32 {
        self.previous_since
    }

    #[must_use]
    pub const fn previous_level(&self) -> f32 {
        self.previous_level
    }

    /// Lift of `asset_key` at `now`, from 0 (resting) to 1 (fully raised).
    #[must_use]
    pub fn level(&self, asset_key: u128, now: f32) -> f32 {
        if self.current == Some(asset_key) {
            rise(now - self.current_since)
        } else if self.previous == Some(asset_key) {
            self.previous_level * fall(now - self.previous_since)
        } else {
            0.0
        }
    }

    /// Move the hover to `asset_key`. Returns whether anything changed.
    ///
    /// The tile being left settles from wherever it was; returning to a tile
    /// that is still settling resumes from its current height, without a jump.
    pub fn set(&mut self, asset_key: Option<u128>, now: f32) -> bool {
        if asset_key == self.current {
            return false;
        }
        let returning_level = asset_key
            .filter(|key| self.previous == Some(*key))
            .map(|key| self.level(key, now));
        let leaving_level = self.current.map_or(0.0, |key| self.level(key, now));
        self.previous = self.current;
        self.previous_since = now;
        self.previous_level = leaving_level;
        self.current = asset_key;
        // Shift the start so the rising curve passes through the level the
        // tile already has: 1 - exp(-rate * (now - since)) = level.
        self.current_since = returning_level.map_or(now, |level| {
            now + (1.0 - level.clamp(0.0, 0.999)).ln() / HOVER_RISE_RATE
        });
        true
    }

    /// Whether either tile is still moving.
    #[must_use]
    pub fn is_animating(&self, now: f32) -> bool {
        let rising = self.current.is_some() && rise(now - self.current_since) < 1.0 - HOVER_SETTLED;
        let falling =
            self.previous.is_some() && self.previous_level * fall(now - self.previous_since) > HOVER_SETTLED;
        rising || falling
    }
}

fn rise(elapsed: f32) -> f32 {
    1.0 - (-HOVER_RISE_RATE * elapsed.max(0.0)).exp()
}

fn fall(elapsed: f32) -> f32 {
    (-HOVER_FALL_RATE * elapsed.max(0.0)).exp()
}

#[cfg(test)]
mod tests {
    use super::HoverState;

    #[test]
    fn hover_rises_in_about_150_ms_and_settles() {
        let mut hover = HoverState::default();
        assert!(hover.set(Some(1), 10.0));
        assert!(
            !hover.set(Some(1), 10.05),
            "re-hovering the same tile changes nothing"
        );
        assert!(hover.level(1, 10.0).abs() < 1.0e-6);
        let at_entry_timing = hover.level(1, 10.15);
        assert!((0.93..0.97).contains(&at_entry_timing), "{at_entry_timing}");
        assert!(hover.is_animating(10.1));
        assert!(!hover.is_animating(10.6));
    }

    #[test]
    fn leaving_is_faster_than_entering_and_starts_from_the_current_height() {
        let mut hover = HoverState::default();
        hover.set(Some(1), 0.0);
        let raised = hover.level(1, 0.05);
        hover.set(Some(2), 0.05);
        assert!(
            (hover.level(1, 0.05) - raised).abs() < 1.0e-6,
            "no jump when the pointer leaves"
        );
        let fall_half = hover.level(1, 0.1) / raised;
        let rise_half = hover.level(2, 0.1);
        assert!(1.0 - fall_half > rise_half, "exit outpaces entry");
        hover.set(None, 0.1);
        assert!(hover.level(2, 0.1) > 0.0);
        assert!(hover.is_animating(0.15));
        assert!(!hover.is_animating(1.0));
    }

    #[test]
    fn returning_to_a_settling_tile_resumes_without_a_jump() {
        let mut hover = HoverState::default();
        hover.set(Some(1), 0.0);
        hover.set(Some(2), 0.3);
        let settling = hover.level(1, 0.33);
        hover.set(Some(1), 0.33);
        assert!((hover.level(1, 0.33) - settling).abs() < 1.0e-4);
        assert!(hover.level(1, 0.4) > settling);
    }
}
