//! Programmatic camera motion.
//!
//! A transition owns a single scalar progress driven by an exact, frame-rate
//! independent critically damped spring. Zoom travels linearly in log2 space
//! and the centre follows the zoom so that a world point which keeps the same
//! screen position at both ends keeps it for the whole flight: zooming into an
//! image no longer slides it sideways before it grows.

use glam::DVec2;

/// Natural frequency of camera flights, in radians per second.
///
/// A critically damped spring at 18 rad/s covers 95% of its travel in about
/// 260 ms, inside the 200–300 ms on-screen movement range of the Presse motion
/// guide, and never overshoots.
pub const DEFAULT_CAMERA_SPRING_FREQUENCY: f64 = 18.0;

/// Logical pixels used to compare pan distances with zoom octaves.
const PAN_REFERENCE_PX: f64 = 512.0;
const SETTLE_SCREEN_PX: f64 = 0.1;
const SETTLE_LOG2_ZOOM: f64 = 1.0e-4;
const SETTLE_SPEED: f64 = 1.0e-2;
const SAME_TARGET_SCREEN_PX: f64 = 0.01;
const SAME_TARGET_LOG2_ZOOM: f64 = 1.0e-6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraTransition {
    from_center: DVec2,
    from_log2_zoom: f64,
    to_center: DVec2,
    to_log2_zoom: f64,
    /// Progress minus one: starts at -1 and settles at 0.
    displacement: f64,
    /// Progress per second.
    velocity: f64,
    angular_frequency: f64,
}

impl CameraTransition {
    #[must_use]
    pub const fn new(from: (DVec2, f64), to: (DVec2, f64), angular_frequency: f64) -> Self {
        Self {
            from_center: from.0,
            from_log2_zoom: from.1,
            to_center: to.0,
            to_log2_zoom: to.1,
            displacement: -1.0,
            velocity: 0.0,
            angular_frequency: angular_frequency.max(1.0),
        }
    }

    /// Start a new flight from the current camera towards a new target while
    /// keeping the current speed, so an interrupted flight bends instead of
    /// stopping and restarting.
    #[must_use]
    pub fn retarget(self, from: (DVec2, f64), to: (DVec2, f64)) -> Self {
        let old_length = self.path_length();
        let mut next = Self::new(from, to, self.angular_frequency);
        let new_length = next.path_length();
        if new_length > f64::EPSILON {
            next.velocity = (self.velocity * old_length / new_length).max(0.0);
        }
        next
    }

    #[must_use]
    pub fn targets(self, world_center: DVec2, log2_zoom: f64) -> bool {
        (self.to_log2_zoom - log2_zoom).abs() < SAME_TARGET_LOG2_ZOOM
            && (self.to_center - world_center).length() * self.to_log2_zoom.exp2() < SAME_TARGET_SCREEN_PX
    }

    /// Whether the flight is too short to be seen at the given zoom.
    #[must_use]
    pub fn is_trivial(self, zoom: f64) -> bool {
        (self.to_log2_zoom - self.from_log2_zoom).abs() < SETTLE_LOG2_ZOOM
            && (self.to_center - self.from_center).length() * zoom < SETTLE_SCREEN_PX
    }

    #[must_use]
    pub const fn target(self) -> (DVec2, f64) {
        (self.to_center, self.to_log2_zoom)
    }

    #[must_use]
    pub fn progress(self) -> f64 {
        1.0 + self.displacement
    }

    /// Advance by `dt_seconds`. Returns `true` once the camera has landed; the
    /// last sample is then exactly the target.
    pub fn step(&mut self, dt_seconds: f64) -> bool {
        if dt_seconds > 0.0 {
            // Exact solution of x'' = -2ωx' - ω²x for one step.
            let omega = self.angular_frequency;
            let coupled = omega.mul_add(self.displacement, self.velocity) * dt_seconds;
            let decay = (-omega * dt_seconds).exp();
            self.displacement = (self.displacement + coupled) * decay;
            self.velocity = omega.mul_add(-coupled, self.velocity) * decay;
        }

        let (center, log2_zoom) = self.sample();
        let landed = (center - self.to_center).length() * log2_zoom.exp2() < SETTLE_SCREEN_PX
            && (log2_zoom - self.to_log2_zoom).abs() < SETTLE_LOG2_ZOOM
            && self.velocity.abs() * self.path_length() < SETTLE_SPEED;
        if landed {
            self.displacement = 0.0;
            self.velocity = 0.0;
        }
        landed
    }

    #[must_use]
    pub fn sample(self) -> (DVec2, f64) {
        if self.displacement == 0.0 {
            return (self.to_center, self.to_log2_zoom);
        }
        let progress = self.progress();
        let zoom_delta = self.to_log2_zoom - self.from_log2_zoom;
        let log2_zoom = zoom_delta.mul_add(progress, self.from_log2_zoom);
        let center_progress = if zoom_delta.abs() > 1.0e-6 {
            let from_inverse = (-self.from_log2_zoom).exp2();
            let to_inverse = (-self.to_log2_zoom).exp2();
            (from_inverse - (-log2_zoom).exp2()) / (from_inverse - to_inverse)
        } else {
            progress
        };
        (
            self.from_center + (self.to_center - self.from_center) * center_progress,
            log2_zoom,
        )
    }

    /// Travel length in a unit mixing zoom octaves and screen pans, used to
    /// carry speed across re-targets and to judge when motion is imperceptible.
    fn path_length(self) -> f64 {
        let zoom = self.from_log2_zoom.max(self.to_log2_zoom).exp2();
        (self.to_log2_zoom - self.from_log2_zoom).abs()
            + (self.to_center - self.from_center).length() * zoom / PAN_REFERENCE_PX
    }
}

#[cfg(test)]
mod tests {
    use glam::DVec2;

    use super::{CameraTransition, DEFAULT_CAMERA_SPRING_FREQUENCY};

    fn seconds_to_rest(transition: &mut CameraTransition, dt: f64) -> f64 {
        let mut elapsed = dt;
        while !transition.step(dt) {
            elapsed += dt;
            assert!(elapsed < 10.0, "transition never settled");
        }
        elapsed
    }

    #[test]
    fn critically_damped_progress_is_monotonic_and_lands_exactly() {
        let mut transition = CameraTransition::new(
            (DVec2::ZERO, 0.0),
            (DVec2::new(4_000.0, -1_500.0), 2.0),
            DEFAULT_CAMERA_SPRING_FREQUENCY,
        );
        let mut previous = transition.progress();
        let mut steps = 0;
        while !transition.step(1.0 / 120.0) {
            let progress = transition.progress();
            assert!(progress >= previous, "progress went backwards");
            assert!(progress <= 1.0, "a critically damped start must not overshoot");
            previous = progress;
            steps += 1;
            assert!(steps < 240, "a camera flight must settle within two seconds");
        }
        assert_eq!(transition.sample(), (DVec2::new(4_000.0, -1_500.0), 2.0));
    }

    #[test]
    fn landing_time_does_not_depend_on_frame_rate() {
        let make = || {
            CameraTransition::new(
                (DVec2::ZERO, -3.0),
                (DVec2::new(800.0, 300.0), 1.0),
                DEFAULT_CAMERA_SPRING_FREQUENCY,
            )
        };
        let mut fast = make();
        let mut slow = make();
        let fast_seconds = seconds_to_rest(&mut fast, 1.0 / 120.0);
        let slow_seconds = seconds_to_rest(&mut slow, 1.0 / 30.0);
        assert!((fast_seconds - slow_seconds).abs() < 0.05);
    }

    #[test]
    fn zoom_flight_keeps_the_shared_anchor_still_on_screen() {
        // Zooming by two octaves around a world point that sits 300 px right of
        // the viewport centre at both ends.
        let anchor_world = DVec2::new(1_000.0, 200.0);
        let anchor_offset_px = DVec2::new(300.0, -120.0);
        let from_zoom: f64 = -1.0;
        let to_zoom: f64 = 1.0;
        let from_center = anchor_world - anchor_offset_px / from_zoom.exp2();
        let to_center = anchor_world - anchor_offset_px / to_zoom.exp2();
        let mut transition = CameraTransition::new(
            (from_center, from_zoom),
            (to_center, to_zoom),
            DEFAULT_CAMERA_SPRING_FREQUENCY,
        );
        for _ in 0..12 {
            transition.step(1.0 / 60.0);
            let (center, log2_zoom) = transition.sample();
            let screen = (anchor_world - center) * log2_zoom.exp2();
            assert!((screen - anchor_offset_px).length() < 1.0e-6);
        }
    }

    #[test]
    fn retarget_keeps_moving_instead_of_restarting_from_rest() {
        let mut transition = CameraTransition::new(
            (DVec2::ZERO, 0.0),
            (DVec2::new(2_000.0, 0.0), 0.0),
            DEFAULT_CAMERA_SPRING_FREQUENCY,
        );
        for _ in 0..6 {
            transition.step(1.0 / 120.0);
        }
        let current = transition.sample();
        let mut bent = transition.retarget(current, (DVec2::new(2_000.0, 600.0), 0.0));
        let at_rest = CameraTransition::new(current, bent.target(), DEFAULT_CAMERA_SPRING_FREQUENCY);
        let mut restarted = at_rest;
        bent.step(1.0 / 120.0);
        restarted.step(1.0 / 120.0);
        assert!(bent.progress() > restarted.progress());
    }
}
