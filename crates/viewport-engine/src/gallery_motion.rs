//! Screen-space choreography for Gallery ↔ Photo and density reflow.
//! Logical layout/camera remain authoritative; these poses describe only the displayed geometry.

use std::collections::BTreeMap;

use crate::{DEFAULT_CAMERA_SPRING_FREQUENCY, WorldRect, ease_out_cubic};

const RING_DELAY_SECONDS: f32 = 0.05;
const LAST_RING: u8 = 7;
// At 18 rad/s the remaining travel is below 0.001% after 0.8 s.
const SPRING_SECONDS: f32 = 0.8;

pub const GALLERY_FOCUS_SECONDS: f32 = 0.24;
pub const GALLERY_REFLOW_SECONDS: f32 = 0.18;
pub const GALLERY_DENSITY_SETTLE_SECONDS: f32 = 0.09;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GalleryPose {
    pub key: u128,
    /// Absolute window coordinates, in logical pixels, independent of viewport resizing.
    pub rect: WorldRect,
    pub opacity: f32,
    pub active: bool,
}

impl GalleryPose {
    #[must_use]
    pub fn scaled(self, anchor: [f64; 2], factor: f64) -> Self {
        Self {
            rect: WorldRect::from_xywh(
                (self.rect.min_x - anchor[0]).mul_add(factor, anchor[0]),
                (self.rect.min_y - anchor[1]).mul_add(factor, anchor[1]),
                self.rect.width() * factor,
                self.rect.height() * factor,
            ),
            ..self
        }
    }
}

#[derive(Debug, Clone)]
pub struct GalleryMotion {
    tracks: Vec<(GalleryPose, GalleryPose)>,
    /// The radial ring of each keyed track for a v2 layout change.
    rings: Option<Vec<u8>>,
    elapsed: f32,
    duration: Option<f32>,
}

impl GalleryMotion {
    /// A live gesture holds its latest displayed geometry until the native input stream settles.
    #[must_use]
    pub fn hold(poses: Vec<GalleryPose>) -> Self {
        Self {
            tracks: poses.into_iter().map(|pose| (pose, pose)).collect(),
            rings: None,
            elapsed: 0.0,
            duration: None,
        }
    }

    /// Retarget using sampled displayed poses, never the previous animation's destination.
    #[must_use]
    pub fn between(from: Vec<GalleryPose>, to: Vec<GalleryPose>, duration: f32) -> Self {
        let mut previous: BTreeMap<_, _> = from.into_iter().map(|pose| (pose.key, pose)).collect();
        let mut tracks: Vec<_> = to
            .into_iter()
            .map(|target| {
                let start = previous.remove(&target.key).unwrap_or(GalleryPose {
                    opacity: 0.0,
                    ..target
                });
                (start, target)
            })
            .collect();
        tracks.extend(previous.into_values().map(|start| {
            (
                start,
                GalleryPose {
                    opacity: 0.0,
                    ..start
                },
            )
        }));
        // The inspected image is always above its neighbours during crossing trajectories.
        tracks.sort_by_key(|(_, target)| target.active);
        Self {
            tracks,
            rings: None,
            elapsed: 0.0,
            duration: Some(duration.max(0.0)),
        }
    }

    /// Morphs from displayed window rectangles, with the active item's spring starting immediately.
    /// `instant` lands every item on its destination, including newly introduced and retiring items.
    #[must_use]
    pub fn morph(from: Vec<GalleryPose>, to: Vec<GalleryPose>, active: u128, instant: bool) -> Self {
        let mut motion = Self::between(from, to, 0.0);
        if instant || motion.tracks.is_empty() {
            return motion;
        }
        let anchor = motion.tracks.iter().find(|(_, target)| target.key == active);
        let rings: Vec<_> = motion
            .tracks
            .iter()
            .map(|(source, target)| {
                if source.key == active {
                    return 0;
                }
                anchor.map_or(1, |(before, after)| {
                    // A new tile belongs to the destination grid. Its distance from a
                    // full-screen source rectangle would collapse every tile into ring one.
                    let (origin, neighbour) = if source.opacity <= 0.0 {
                        (after, target)
                    } else {
                        (before, source)
                    };
                    let [cx, cy] = origin.rect.center();
                    let [x, y] = neighbour.rect.center();
                    let distance = ((x - cx) / origin.rect.width().max(1.0))
                        .hypot((y - cy) / origin.rect.height().max(1.0));
                    (1..LAST_RING)
                        .find(|&ring| distance < f64::from(ring) + 0.5)
                        .unwrap_or(LAST_RING)
                })
            })
            .collect();
        motion.duration = Some(f32::mul_add(
            f32::from(rings.iter().copied().max().unwrap_or(0)),
            RING_DELAY_SECONDS,
            SPRING_SECONDS,
        ));
        motion.rings = Some(rings);
        motion
    }

    #[must_use]
    pub const fn is_animating(&self) -> bool {
        self.duration.is_some()
    }

    /// Returns true once the final pose is reached. A held gesture never completes by itself.
    pub fn advance(&mut self, seconds: f32) -> bool {
        let Some(duration) = self.duration else {
            return false;
        };
        if seconds.is_finite() {
            self.elapsed += seconds.max(0.0);
        }
        self.elapsed >= duration
    }

    #[must_use]
    pub fn sample(&self) -> Vec<GalleryPose> {
        let progress = self.duration.map_or(0.0, |duration| {
            if duration <= 0.0 {
                1.0
            } else {
                (self.elapsed / duration).clamp(0.0, 1.0)
            }
        });
        let position = f64::from(ease_out_cubic(progress));
        let spring = self.rings.as_ref().map(|_| {
            std::array::from_fn::<_, 8, _>(|ring| {
                #[allow(clippy::cast_precision_loss, reason = "eight rings")]
                let t = (ring as f32).mul_add(-RING_DELAY_SECONDS, self.elapsed);
                if t >= SPRING_SECONDS || self.duration.is_some_and(|end| self.elapsed >= end) {
                    1.0
                } else {
                    let wt = DEFAULT_CAMERA_SPRING_FREQUENCY * f64::from(t.max(0.0));
                    (1.0 + wt).mul_add(-(-wt).exp(), 1.0)
                }
            })
        });
        self.tracks
            .iter()
            .enumerate()
            .map(|(index, (from, to))| {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "opacity progress is between zero and one"
                )]
                let (position, progress) = match (&self.rings, &spring) {
                    (Some(rings), Some(values)) => {
                        let value = values[usize::from(rings[index])];
                        (value, value as f32)
                    }
                    _ => (position, progress),
                };
                if spring.is_some() && position >= 1.0 {
                    return *to;
                }
                let start = from.rect.to_xywh();
                let end = to.rect.to_xywh();
                let rect: [f64; 4] =
                    std::array::from_fn(|axis| (end[axis] - start[axis]).mul_add(position, start[axis]));
                GalleryPose {
                    rect: WorldRect::from_xywh(rect[0], rect[1], rect[2], rect[3]),
                    // Opacity has its own clock: geometry advances quickly, context fades steadily.
                    opacity: (to.opacity - from.opacity).mul_add(progress, from.opacity),
                    ..*to
                }
            })
            .collect()
    }

    pub fn translate(&mut self, delta: [f64; 2]) {
        for (from, to) in &mut self.tracks {
            from.rect = from.rect.translated(delta[0], delta[1]);
            to.rect = to.rect.translated(delta[0], delta[1]);
        }
    }
}

/// Surrounding images move outwards without sharing the selected image's enlargement.
#[must_use]
pub fn gallery_focus_destination(grid: &[GalleryPose], photo: GalleryPose) -> Vec<GalleryPose> {
    let Some(thumbnail) = grid.iter().find(|pose| pose.key == photo.key) else {
        return vec![photo];
    };
    let origin = thumbnail.rect.center();
    let destination = photo.rect.center();
    let growth = [
        (photo.rect.width() - thumbnail.rect.width()).max(0.0) * 0.6,
        (photo.rect.height() - thumbnail.rect.height()).max(0.0) * 0.6,
    ];
    grid.iter()
        .map(|pose| {
            if pose.key == photo.key {
                return photo;
            }
            let center = pose.rect.center();
            // Smooth direction avoids moving near-aligned neighbours sideways by a whole image width.
            let direction = [
                ((center[0] - origin[0]) / thumbnail.rect.width().max(1.0)).clamp(-1.0, 1.0),
                ((center[1] - origin[1]) / thumbnail.rect.height().max(1.0)).clamp(-1.0, 1.0),
            ];
            GalleryPose {
                rect: pose.rect.translated(
                    direction[0].mul_add(growth[0], destination[0] - origin[0]),
                    direction[1].mul_add(growth[1], destination[1] - origin[1]),
                ),
                opacity: 0.0,
                active: false,
                ..*pose
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(key: u128, x: f64) -> GalleryPose {
        GalleryPose {
            key,
            rect: WorldRect::from_xywh(x, 100.0, 120.0, 80.0),
            opacity: 1.0,
            active: key == 2,
        }
    }

    #[test]
    fn focus_preserves_neighbour_size_and_photo_aspect() -> Result<(), &'static str> {
        let grid = vec![pose(1, 0.0), pose(2, 140.0), pose(3, 280.0)];
        let photo = GalleryPose {
            rect: WorldRect::from_xywh(80.0, 50.0, 480.0, 320.0),
            ..grid[1]
        };
        let end = gallery_focus_destination(&grid, photo);
        let mut motion = GalleryMotion::between(grid, end, GALLERY_FOCUS_SECONDS);
        for _ in 0..24 {
            motion.advance(0.01);
            let sample = motion.sample();
            for neighbour in sample.iter().filter(|item| !item.active) {
                assert!((neighbour.rect.width() - 120.0).abs() < 0.001);
                assert!((neighbour.rect.height() - 80.0).abs() < 0.001);
            }
            let active = sample.iter().find(|item| item.active).ok_or("active photo")?;
            assert!((active.rect.width() / active.rect.height() - 1.5).abs() < 0.001);
        }
        assert_eq!(motion.sample().last().ok_or("photo on top")?.rect, photo.rect);
        Ok(())
    }

    #[test]
    fn reversal_starts_at_the_displayed_pose_and_restores_every_item() {
        let grid = vec![pose(1, 0.0), pose(2, 140.0)];
        let photo = grid[1].scaled([200.0, 140.0], 4.0);
        let mut opening = GalleryMotion::between(grid.clone(), gallery_focus_destination(&grid, photo), 0.24);
        opening.advance(0.08);
        let visible = opening.sample();
        let mut closing = GalleryMotion::between(visible.clone(), grid.clone(), 0.24);
        assert_eq!(closing.sample(), visible);
        assert!(closing.advance(0.24));
        assert_eq!(closing.sample(), grid);
    }

    #[test]
    fn density_scaling_keeps_the_gesture_anchor_stationary() {
        let original = pose(2, 140.0);
        let anchor = original.rect.center();
        let scaled = original.scaled(anchor, 0.5);
        assert!(
            scaled
                .rect
                .center()
                .iter()
                .zip(anchor)
                .all(|(actual, expected)| (actual - expected).abs() < 0.001)
        );
        let mut hold = GalleryMotion::hold(vec![scaled]);
        assert!(!hold.advance(10.0));
        assert_eq!(hold.sample(), vec![scaled]);
    }

    #[test]
    fn scrolling_moves_the_displayed_pose_and_destination_together() {
        let start = pose(2, 140.0);
        let end = start.scaled([200.0, 140.0], 0.5);
        let mut motion = GalleryMotion::between(vec![start], vec![end], 0.18);
        motion.advance(0.06);
        let displayed = motion.sample()[0];
        motion.translate([0.0, -37.0]);
        assert_eq!(motion.sample()[0].rect, displayed.rect.translated(0.0, -37.0));
        motion.advance(0.18);
        assert_eq!(motion.sample()[0].rect, end.rect.translated(0.0, -37.0));
    }

    #[test]
    fn reduced_motion_and_new_items_have_explicit_endpoints() {
        let before = vec![pose(1, 0.0)];
        let after = vec![pose(2, 140.0)];
        let mut motion = GalleryMotion::between(before, after.clone(), 0.0);
        assert!(motion.advance(0.0));
        let visible: Vec<_> = motion
            .sample()
            .into_iter()
            .filter(|pose| pose.opacity > 0.0)
            .collect();
        assert_eq!(visible, after);
    }
}
