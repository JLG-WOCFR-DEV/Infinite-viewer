//! Prepared native note transforms. Broad bounds only reject; exact corners decide occlusion.
#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub(super) rect: [f64; 4],
    pub(super) bounds: [f64; 4],
    sin: f64,
    cos: f64,
    unrotated: bool,
}
impl Geometry {
    pub(super) fn new(rect: [f64; 4], rotation: f64) -> Self {
        let (sin, cos) = rotation.to_radians().sin_cos();
        let mut geometry = Self {
            rect,
            sin,
            cos,
            unrotated: rotation == 0.0,
            bounds: [0.0; 4],
        };
        geometry.bounds = bounds(&geometry.corners([0.0, 0.0, 1.0, 1.0]));
        geometry
    }
    pub(super) fn local_point(&self, point: [f64; 2]) -> [f64; 2] {
        let rect = self.rect;
        if self.unrotated {
            return [point[0] - rect[0], point[1] - rect[1]];
        }
        let dx = rect[2].mul_add(-0.5, point[0] - rect[0]);
        let dy = rect[3].mul_add(-0.5, point[1] - rect[1]);
        [
            rect[2].mul_add(0.5, self.cos.mul_add(dx, self.sin * dy)),
            rect[3].mul_add(0.5, (-self.sin).mul_add(dx, self.cos * dy)),
        ]
    }
    pub(super) fn corners(&self, local: [f64; 4]) -> [[f64; 2]; 4] {
        let rect = self.rect;
        [
            [local[0], local[1]],
            [local[0] + local[2], local[1]],
            [local[0], local[1] + local[3]],
            [local[0] + local[2], local[1] + local[3]],
        ]
        .map(|point| {
            let dx = (point[0] - 0.5) * rect[2];
            let dy = (point[1] - 0.5) * rect[3];
            [
                rect[2].mul_add(0.5, self.cos.mul_add(dx, -self.sin * dy) + rect[0]),
                rect[3].mul_add(0.5, self.sin.mul_add(dx, self.cos * dy) + rect[1]),
            ]
        })
    }
    pub(super) fn covers(&self, corners: &[[f64; 2]; 4], region: [f64; 4]) -> bool {
        if self.bounds[0] > region[0]
            || self.bounds[1] > region[1]
            || self.bounds[2] < region[2]
            || self.bounds[3] < region[3]
        {
            return false;
        }
        corners.iter().all(|&point| {
            let point = self.local_point(point);
            point[0] >= 0.0 && point[1] >= 0.0 && point[0] <= self.rect[2] && point[1] <= self.rect[3]
        })
    }
    pub(super) fn intersects(&self, other: &Self) -> bool {
        self.bounds[0] < other.bounds[2]
            && self.bounds[2] > other.bounds[0]
            && self.bounds[1] < other.bounds[3]
            && self.bounds[3] > other.bounds[1]
    }
}
pub(super) fn bounds(corners: &[[f64; 2]; 4]) -> [f64; 4] {
    corners.iter().fold(
        [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY],
        |mut bounds, point| {
            bounds[0] = bounds[0].min(point[0]);
            bounds[1] = bounds[1].min(point[1]);
            bounds[2] = bounds[2].max(point[0]);
            bounds[3] = bounds[3].max(point[1]);
            bounds
        },
    )
}
