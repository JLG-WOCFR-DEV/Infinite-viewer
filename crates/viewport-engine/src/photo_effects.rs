//! Presentation of the first preview and of the pointer over a fitted photo.

#[derive(Debug, Clone, Copy)]
pub struct PhotoEffects {
    pub opacity: f32,
    pub hover: f32,
}

impl Default for PhotoEffects {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            hover: 0.0,
        }
    }
}

impl PhotoEffects {
    /// Only the first accepted pixels of a new photo start the reveal.
    pub const fn reveal(&mut self) {
        self.opacity = 0.0;
        self.hover = 0.0;
    }

    #[must_use]
    pub const fn moving(self, hovered: bool) -> bool {
        self.opacity < 1.0 || (hovered && self.hover < 1.0) || (!hovered && self.hover > 0.0)
    }

    /// Exponential approach from the displayed level, including when the pointer reverses mid-flight.
    pub fn tick(&mut self, seconds: f32, hovered: bool) {
        fn approach(current: f32, target: f32, rate: f32, seconds: f32) -> f32 {
            let remaining = (current - target) * (-rate * seconds).exp();
            if remaining.abs() < 0.002 {
                target
            } else {
                target + remaining
            }
        }
        if seconds.is_finite() && seconds > 0.0 {
            self.opacity = approach(self.opacity, 1.0, 14.0, seconds);
            self.hover = if hovered {
                approach(self.hover, 1.0, 20.0, seconds)
            } else {
                approach(self.hover, 0.0, 30.0, seconds)
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_and_reversible_hover_finish_at_rest() {
        let mut effects = PhotoEffects::default();
        assert!(!effects.moving(false));
        effects.reveal();
        effects.tick(0.15, true);
        assert!((effects.hover - 0.95).abs() < 0.001);
        effects.tick(0.06, false);
        assert!((effects.opacity - 0.947).abs() < 0.002);
        assert!((effects.hover - 0.157).abs() < 0.002);
        effects.tick(1.0, true);
        assert!(!effects.moving(true));
        effects.tick(1.0, false);
        assert!(!effects.moving(false));
    }
}
