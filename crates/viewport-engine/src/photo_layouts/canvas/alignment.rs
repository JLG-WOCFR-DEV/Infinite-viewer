use crate::WorldRect;
use glam::DVec2;

pub(super) struct Targets {
    pub source: WorldRect,
    pub targets: Vec<WorldRect>,
}

const fn coordinates(rect: WorldRect, axis: usize) -> [f64; 3] {
    if axis == 0 {
        [rect.min_x, rect.center()[0], rect.max_x]
    } else {
        [rect.min_y, rect.center()[1], rect.max_y]
    }
}

impl Targets {
    pub fn snap(&self, delta: DVec2) -> (DVec2, [Option<WorldRect>; 2]) {
        let source = self.source.translated(delta.x, delta.y);
        let mut correction = DVec2::ZERO;
        let mut matches = [None; 2];
        for (axis, best) in matches.iter_mut().enumerate() {
            let mut distance = 6.0;
            let anchors = coordinates(source, axis);
            for &target in &self.targets {
                for to in coordinates(target, axis) {
                    for from in anchors {
                        let shift = to - from;
                        if shift.abs() < distance {
                            distance = shift.abs();
                            correction[axis] = shift;
                            *best = Some((to, target));
                        }
                    }
                }
            }
        }
        let aligned = source.translated(correction.x, correction.y);
        let guides = std::array::from_fn(|axis| {
            let (at, target) = matches[axis]?;
            let [a, _, b] = coordinates(aligned, 1 - axis);
            let [c, _, d] = coordinates(target, 1 - axis);
            let start = a.min(c);
            let length = b.max(d) - start;
            Some(if axis == 0 {
                WorldRect::from_xywh(at, start, 1.0, length)
            } else {
                WorldRect::from_xywh(start, at, length, 1.0)
            })
        });
        (correction, guides)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_edge_and_center_align_independently() {
        let group = WorldRect::from_xywh(-50.0, -20.0, 100.0, 40.0);
        let horizontal_neighbor = WorldRect::from_xywh(80.0, 100.0, 10.0, 10.0);
        let vertical_neighbor = WorldRect::from_xywh(180.0, 29.0, 10.0, 10.0);
        let targets = Targets {
            source: group,
            targets: vec![horizontal_neighbor, vertical_neighbor],
        };
        let (offset, guides) = targets.snap(DVec2::new(29.0, 33.0));
        assert_eq!(offset, DVec2::new(1.0, 1.0));
        assert_eq!(guides[0], Some(WorldRect::from_xywh(80.0, 14.0, 1.0, 96.0)));
        assert_eq!(guides[1], Some(WorldRect::from_xywh(-20.0, 34.0, 210.0, 1.0)));
    }
}
