//! Chromatic adaptation, and RGB → XYZ for primaries given as chromaticities rather than a [`Primaries`] value.
//!
//! ICC profiles describe colour in a D50 connection space and `OpenEXR` files may carry any white point, while the
//! working space is D65. Bradford is the adaptation ICC.1 recommends and that colour management systems apply.
//!
//! [`Primaries`]: crate::primaries::Primaries

#![allow(
    clippy::suboptimal_flops,
    reason = "reference math keeps the published formula order so it can be checked against the standards"
)]

use crate::matrix::{IDENTITY, Mat3, Rgb, invert, mul, mul_vec};
use crate::primaries::xy_to_xyz;

/// The ICC profile connection space white (D50, ICC.1 7.2.16), as CIE XYZ.
pub const ICC_D50_XYZ: Rgb = [0.9642, 1.0, 0.8249];

/// Bradford cone response matrix.
const BRADFORD: Mat3 = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

/// Bradford adaptation of CIE XYZ from the `from` white to the `to` white, both as XYZ.
///
/// Returns `None` when a white is not finite or has a zero cone response.
#[must_use]
pub fn bradford(from: Rgb, to: Rgb) -> Option<Mat3> {
    #[allow(
        clippy::float_cmp,
        reason = "only bit-identical whites skip the adaptation, so it is exactly the identity"
    )]
    if from == to {
        return Some(IDENTITY);
    }
    let (source, target) = (mul_vec(&BRADFORD, from), mul_vec(&BRADFORD, to));
    let mut gain = [[0.0; 3]; 3];
    for (channel, row) in gain.iter_mut().enumerate() {
        let ratio = target[channel] / source[channel];
        if !ratio.is_finite() || ratio <= 0.0 {
            return None;
        }
        row[channel] = ratio;
    }
    Some(mul(&invert(&BRADFORD)?, &mul(&gain, &BRADFORD)))
}

/// Linear RGB → CIE XYZ for red, green, blue and white xy chromaticities, normalised so that white has Y = 1.
///
/// A primary may have y = 0, like the Z axis of XYZ-encoded `OpenEXR` files at (0, 0): only its direction
/// (x, y, 1 − x − y) matters, and the white's scale fixes its length. The white needs y > 0.
///
/// Returns `None` when the chromaticities are not finite, the white has y ≤ 0, or the primaries are linearly
/// dependent.
#[must_use]
pub fn rgb_to_xyz_for(chromaticities: [[f64; 2]; 4]) -> Option<Mat3> {
    let [red, green, blue, white] = chromaticities;
    if chromaticities.iter().flatten().any(|v| !v.is_finite()) || white[1] <= 0.0 {
        return None;
    }
    let direction = |xy: [f64; 2]| [xy[0], xy[1], 1.0 - xy[0] - xy[1]];
    let (red, green, blue, white) = (
        direction(red),
        direction(green),
        direction(blue),
        xy_to_xyz(white),
    );
    let columns = [
        [red[0], green[0], blue[0]],
        [red[1], green[1], blue[1]],
        [red[2], green[2], blue[2]],
    ];
    let scale = mul_vec(&invert(&columns)?, white);
    let matrix = columns.map(|row| [row[0] * scale[0], row[1] * scale[1], row[2] * scale[2]]);
    matrix.iter().flatten().all(|v| v.is_finite()).then_some(matrix)
}
