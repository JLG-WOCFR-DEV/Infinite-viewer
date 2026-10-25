//! CIELAB and the CIEDE2000 colour difference, used to measure decoder and output fidelity.
//!
//! The reference white is D65 on the relative scale: Y = 1.0 at SDR reference white.

#![allow(
    clippy::suboptimal_flops,
    reason = "reference math keeps the published formula order so it can be checked against the standards"
)]

use crate::matrix::{Rgb, mul_vec};
use crate::primaries::{D65_XY, Primaries, xy_to_xyz};

/// CIE XYZ → CIELAB, D65 white.
#[must_use]
pub fn xyz_to_lab(xyz: Rgb) -> Rgb {
    let white = xy_to_xyz(D65_XY);
    let f = |t: f64| {
        let d = 6.0 / 29.0;
        if t > d * d * d {
            t.cbrt()
        } else {
            t / (3.0 * d * d) + 4.0 / 29.0
        }
    };
    let (fx, fy, fz) = (f(xyz[0] / white[0]), f(xyz[1] / white[1]), f(xyz[2] / white[2]));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// Linear RGB in `primaries` → CIELAB.
#[must_use]
pub fn lab_from_linear(primaries: Primaries, rgb: Rgb) -> Rgb {
    xyz_to_lab(mul_vec(&primaries.rgb_to_xyz(), rgb))
}

/// Hue angle in degrees, in [0, 360).
fn hue_degrees(b: f64, a: f64) -> f64 {
    if a == 0.0 && b == 0.0 {
        return 0.0;
    }
    let h = b.atan2(a).to_degrees();
    if h < 0.0 { h + 360.0 } else { h }
}

/// CIEDE2000 colour difference (Sharma, Wu and Dalal, 2005).
#[must_use]
pub fn delta_e2000(lab1: Rgb, lab2: Rgb) -> f64 {
    let [l1, a1, b1] = lab1;
    let [l2, a2, b2] = lab2;
    let pow25_7 = 25f64.powi(7);
    let chroma_mean = f64::midpoint(a1.hypot(b1), a2.hypot(b2));
    let chroma_mean7 = chroma_mean.powi(7);
    let g = 0.5 * (1.0 - (chroma_mean7 / (chroma_mean7 + pow25_7)).sqrt());
    let a1_prime = a1 * (1.0 + g);
    let a2_prime = a2 * (1.0 + g);
    let c1_prime = a1_prime.hypot(b1);
    let c2_prime = a2_prime.hypot(b2);
    let h1_prime = hue_degrees(b1, a1_prime);
    let h2_prime = hue_degrees(b2, a2_prime);
    let chroma_product = c1_prime * c2_prime;

    let delta_l = l2 - l1;
    let delta_c = c2_prime - c1_prime;
    let hue_difference = h2_prime - h1_prime;
    let delta_h_angle = if chroma_product == 0.0 {
        0.0
    } else if hue_difference.abs() <= 180.0 {
        hue_difference
    } else if hue_difference > 180.0 {
        hue_difference - 360.0
    } else {
        hue_difference + 360.0
    };
    let delta_h = 2.0 * chroma_product.sqrt() * (delta_h_angle.to_radians() / 2.0).sin();

    let l_mean = f64::midpoint(l1, l2);
    let c_mean = f64::midpoint(c1_prime, c2_prime);
    let hue_sum = h1_prime + h2_prime;
    let h_mean = if chroma_product == 0.0 {
        hue_sum
    } else if (h1_prime - h2_prime).abs() <= 180.0 {
        hue_sum / 2.0
    } else if hue_sum < 360.0 {
        f64::midpoint(hue_sum, 360.0)
    } else {
        (hue_sum - 360.0) / 2.0
    };

    let t = 1.0 - 0.17 * (h_mean - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h_mean).to_radians().cos()
        + 0.32 * (3.0 * h_mean + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h_mean - 63.0).to_radians().cos();
    let delta_theta = 30.0 * (-((h_mean - 275.0) / 25.0).powi(2)).exp();
    let c_mean7 = c_mean.powi(7);
    let r_c = 2.0 * (c_mean7 / (c_mean7 + pow25_7)).sqrt();
    let s_l = 1.0 + 0.015 * (l_mean - 50.0).powi(2) / (20.0 + (l_mean - 50.0).powi(2)).sqrt();
    let s_c = 1.0 + 0.045 * c_mean;
    let s_h = 1.0 + 0.015 * c_mean * t;
    let r_t = -(2.0 * delta_theta).to_radians().sin() * r_c;
    let (l_term, c_term, h_term) = (delta_l / s_l, delta_c / s_c, delta_h / s_h);
    (l_term.powi(2) + c_term.powi(2) + h_term.powi(2) + r_t * c_term * h_term).sqrt()
}
