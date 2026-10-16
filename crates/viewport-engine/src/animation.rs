//! Frame timing independent of the renderer, operating system and UI.

use std::num::NonZeroU32;
use std::time::Duration;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PlaybackSpeed {
    Quarter,
    Half,
    #[default]
    Normal,
    Double,
    Quadruple,
}

impl PlaybackSpeed {
    #[must_use]
    pub const fn multiplier(self) -> f64 {
        match self {
            Self::Quarter => 0.25,
            Self::Half => 0.5,
            Self::Normal => 1.0,
            Self::Double => 2.0,
            Self::Quadruple => 4.0,
        }
    }

    fn scale(self, elapsed: Duration) -> Duration {
        match self {
            Self::Quarter => elapsed / 4,
            Self::Half => elapsed / 2,
            Self::Normal => elapsed,
            Self::Double => elapsed.saturating_mul(2),
            Self::Quadruple => elapsed.saturating_mul(4),
        }
    }
}

/// A native clock for composited frames with variable durations. A `None` play count
/// loops indefinitely; a finite count holds the last frame when playback finishes.
#[derive(Debug, Clone)]
pub struct AnimationTimeline {
    frame_ends: Vec<Duration>,
    cycle: Duration,
    position: Duration,
    plays: Option<NonZeroU32>,
    playing: bool,
    speed: PlaybackSpeed,
}

impl AnimationTimeline {
    /// Creates a paused timeline. Empty, zero-duration and overflowing sequences are rejected.
    #[must_use]
    pub fn new(durations: &[Duration], plays: Option<NonZeroU32>) -> Option<Self> {
        if durations.is_empty() {
            return None;
        }
        let mut cycle = Duration::ZERO;
        let mut frame_ends = Vec::with_capacity(durations.len());
        for &duration in durations {
            if duration.is_zero() {
                return None;
            }
            cycle = cycle.checked_add(duration)?;
            frame_ends.push(cycle);
        }
        Some(Self {
            frame_ends,
            cycle,
            position: Duration::ZERO,
            plays,
            playing: false,
            speed: PlaybackSpeed::Normal,
        })
    }

    fn end_position(&self) -> Option<Duration> {
        self.plays.map(|plays| self.cycle.saturating_mul(plays.get()))
    }

    #[must_use]
    pub fn frame_index(&self) -> usize {
        if self.end_position().is_some_and(|end| self.position >= end) {
            return self.frame_ends.len() - 1;
        }
        let within_cycle = self.position.as_nanos() % self.cycle.as_nanos();
        self.frame_ends
            .partition_point(|end| end.as_nanos() <= within_cycle)
    }

    #[must_use]
    pub const fn frame_count(&self) -> usize {
        self.frame_ends.len()
    }

    #[must_use]
    pub const fn is_playing(&self) -> bool {
        self.playing
    }

    #[must_use]
    pub const fn speed(&self) -> PlaybackSpeed {
        self.speed
    }

    pub fn play(&mut self) {
        if self.end_position().is_some_and(|end| self.position >= end) {
            self.position = Duration::ZERO;
        }
        self.playing = true;
    }

    pub const fn pause(&mut self) {
        self.playing = false;
    }

    pub const fn set_speed(&mut self, speed: PlaybackSpeed) {
        self.speed = speed;
    }

    /// Selects a frame and pauses. Invalid indices leave both the playhead and playback unchanged.
    pub fn seek(&mut self, index: usize) -> bool {
        if index >= self.frame_ends.len() {
            return false;
        }
        self.position = index
            .checked_sub(1)
            .map_or(Duration::ZERO, |previous| self.frame_ends[previous]);
        self.pause();
        true
    }

    /// Advances from native elapsed time, skipping intermediate frames after a delayed tick.
    /// Returns whether the displayed frame changed; it never allocates or decodes per tick.
    pub fn advance(&mut self, elapsed: Duration) -> bool {
        if !self.playing {
            return false;
        }
        let previous = self.frame_index();
        self.position = self.position.saturating_add(self.speed.scale(elapsed));
        if let Some(end) = self.end_position()
            && self.position >= end
        {
            self.position = end;
            self.pause();
        }
        self.frame_index() != previous
    }
}

#[cfg(test)]
mod tests {
    use super::{AnimationTimeline, PlaybackSpeed};
    use std::num::NonZeroU32;
    use std::time::Duration;

    fn timeline(plays: Option<NonZeroU32>) -> Result<AnimationTimeline, &'static str> {
        AnimationTimeline::new(
            &[
                Duration::from_millis(10),
                Duration::from_millis(20),
                Duration::from_millis(30),
            ],
            plays,
        )
        .ok_or("invalid fixture")
    }

    #[test]
    fn variable_durations_and_delayed_ticks_follow_the_native_clock() -> Result<(), &'static str> {
        let mut player = timeline(None)?;
        assert!(!player.advance(Duration::from_millis(15)));
        player.play();
        assert!(player.advance(Duration::from_millis(10)));
        assert_eq!(player.frame_index(), 1);
        assert!(!player.advance(Duration::from_millis(19)));
        assert!(!player.advance(Duration::from_millis(101)));
        assert_eq!(player.frame_index(), 1); // A delayed tick returning to the same frame needs no upload.
        assert!(player.advance(Duration::from_millis(20)));
        assert_eq!(player.frame_index(), 2);
        Ok(())
    }

    #[test]
    fn finite_play_count_holds_last_frame_and_replay_starts_at_first() -> Result<(), &'static str> {
        let mut player = timeline(NonZeroU32::new(2))?;
        player.play();
        player.advance(Duration::from_millis(200));
        assert_eq!(player.frame_index(), 2);
        assert!(!player.is_playing());
        player.play();
        assert_eq!(player.frame_index(), 0);
        assert!(player.is_playing());
        Ok(())
    }

    #[test]
    fn selecting_a_frame_pauses_and_invalid_seeks_preserve_state() -> Result<(), &'static str> {
        let mut player = timeline(None)?;
        player.play();
        assert!(!player.seek(3));
        assert!(player.is_playing());
        assert!(player.seek(2));
        assert_eq!(player.frame_index(), 2);
        assert!(!player.is_playing());
        player.play();
        player.advance(Duration::from_millis(30));
        assert_eq!(player.frame_index(), 0);
        Ok(())
    }

    #[test]
    fn speed_changes_keep_the_current_playhead_and_pause_freezes_it() -> Result<(), &'static str> {
        let mut player = timeline(None)?;
        player.set_speed(PlaybackSpeed::Half);
        player.play();
        player.advance(Duration::from_millis(20));
        assert_eq!(player.frame_index(), 1);
        player.set_speed(PlaybackSpeed::Double);
        player.advance(Duration::from_millis(10));
        assert_eq!(player.frame_index(), 2);
        player.pause();
        player.advance(Duration::from_secs(1));
        assert_eq!(player.frame_index(), 2);
        Ok(())
    }

    #[test]
    fn malformed_durations_and_extreme_elapsed_time_are_bounded() -> Result<(), &'static str> {
        assert!(AnimationTimeline::new(&[], None).is_none());
        assert!(AnimationTimeline::new(&[Duration::ZERO], None).is_none());
        assert!(AnimationTimeline::new(&[Duration::MAX, Duration::from_nanos(1)], None).is_none());
        let mut player = timeline(NonZeroU32::new(1))?;
        player.set_speed(PlaybackSpeed::Quadruple);
        player.play();
        player.advance(Duration::MAX);
        assert_eq!(player.frame_index(), 2);
        assert!(!player.is_playing());
        Ok(())
    }
}
