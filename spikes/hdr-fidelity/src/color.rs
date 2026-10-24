//! f64 reference colour math. Everything the GPU does is re-derived here independently so the
//! comparisons in `fidelity` are not a shader checking itself.
//!
//! Working-space convention (proposed for the future `media` crate):
//! linear Rec.2020 (D65), relative scale where 1.0 = SDR reference white = 203 cd/m² (BT.2408).

pub type Mat3 = [[f64; 3]; 3];
pub type Rgb = [f64; 3];

/// Reference white used to place PQ/HLG absolute luminance on the relative working scale.
pub const REFERENCE_WHITE_NITS: f64 = 203.0;
/// scRGB defines 1.0 as 80 cd/m².
pub const SCRGB_UNIT_NITS: f64 = 80.0;
/// Nominal peak of the HLG reference display (BT.2100 / BT.2408).
pub const HLG_NOMINAL_PEAK_NITS: f64 = 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Primaries {
    Srgb,
    DisplayP3,
    Rec2020,
}

impl Primaries {
    /// xy chromaticities of R, G, B and the white point (all D65 here).
    const fn chromaticities(self) -> [[f64; 2]; 4] {
        const D65: [f64; 2] = [0.3127, 0.3290];
        match self {
            Self::Srgb => [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060], D65],
            Self::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060], D65],
            Self::Rec2020 => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046], D65],
        }
    }

    /// H.273 colour primaries code point.
    #[must_use]
    pub const fn from_cicp(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Srgb),
            9 => Some(Self::Rec2020),
            12 => Some(Self::DisplayP3),
            _ => None,
        }
    }

    #[must_use]
    pub fn to_xyz(self) -> Mat3 {
        let [r, g, b, w] = self.chromaticities();
        let xyz = |c: [f64; 2]| [c[0] / c[1], 1.0, (1.0 - c[0] - c[1]) / c[1]];
        let (xr, xg, xb, xw) = (xyz(r), xyz(g), xyz(b), xyz(w));
        let m = [[xr[0], xg[0], xb[0]], [xr[1], xg[1], xb[1]], [xr[2], xg[2], xb[2]]];
        let s = mul_vec(&invert(&m), xw);
        [
            [m[0][0] * s[0], m[0][1] * s[1], m[0][2] * s[2]],
            [m[1][0] * s[0], m[1][1] * s[1], m[1][2] * s[2]],
            [m[2][0] * s[0], m[2][1] * s[1], m[2][2] * s[2]],
        ]
    }
}

/// Matrix converting linear RGB in `from` primaries to linear RGB in `to` primaries.
#[must_use]
pub fn conversion(from: Primaries, to: Primaries) -> Mat3 {
    mul(&invert(&to.to_xyz()), &from.to_xyz())
}

#[must_use]
pub fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

#[must_use]
pub fn mul_vec(m: &Mat3, v: Rgb) -> Rgb {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

#[must_use]
pub fn invert(m: &Mat3) -> Mat3 {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let inv = 1.0 / det;
    [
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv,
        ],
    ]
}

// ---------------------------------------------------------------------------------------------
// Transfer functions. Signals are in [0, 1]; "linear" is relative unless stated as nits.

#[must_use]
pub fn srgb_eotf(v: f64) -> f64 {
    let a = v.abs();
    let l = if a <= 0.040_45 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) };
    l.copysign(v)
}

#[must_use]
pub fn srgb_oetf(l: f64) -> f64 {
    let a = l.abs();
    let v = if a <= 0.003_130_8 { a * 12.92 } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
    v.copysign(l)
}

const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// PQ signal → absolute luminance in cd/m².
#[must_use]
pub fn pq_eotf_nits(e: f64) -> f64 {
    let p = e.clamp(0.0, 1.0).powf(1.0 / PQ_M2);
    10_000.0 * ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

/// Absolute luminance in cd/m² → PQ signal.
#[must_use]
pub fn pq_inverse_eotf(nits: f64) -> f64 {
    let y = (nits / 10_000.0).clamp(0.0, 1.0).powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)).powf(PQ_M2)
}

const HLG_A: f64 = 0.178_832_77;
const HLG_B: f64 = 1.0 - 4.0 * HLG_A;
const HLG_C: f64 = 0.559_910_73; // 0.5 - a * ln(4a)

#[must_use]
pub fn hlg_oetf(scene: f64) -> f64 {
    let e = scene.max(0.0);
    if e <= 1.0 / 12.0 { (3.0 * e).sqrt() } else { HLG_A * (12.0 * e - HLG_B).ln() + HLG_C }
}

#[must_use]
pub fn hlg_inverse_oetf(v: f64) -> f64 {
    let v = v.max(0.0);
    if v <= 0.5 { v * v / 3.0 } else { (((v - HLG_C) / HLG_A).exp() + HLG_B) / 12.0 }
}

/// BT.2100 HLG system gamma for a display of nominal peak `lw` cd/m².
#[must_use]
pub fn hlg_system_gamma(lw: f64) -> f64 {
    1.2 + 0.42 * (lw / 1000.0).log10()
}

/// HLG signal (Rec.2020 RGB) → display light in cd/m² on a `lw`-nit display (OOTF applied).
#[must_use]
pub fn hlg_to_display_nits(signal: Rgb, lw: f64) -> Rgb {
    let scene = signal.map(hlg_inverse_oetf);
    let ys = luminance(Primaries::Rec2020, scene);
    let gain = lw * ys.max(0.0).powf(hlg_system_gamma(lw) - 1.0);
    scene.map(|c| c * gain)
}

/// Display light in cd/m² (Rec.2020) → HLG signal for a `lw`-nit display (inverse OOTF).
#[must_use]
pub fn display_nits_to_hlg(display: Rgb, lw: f64) -> Rgb {
    let yd = luminance(Primaries::Rec2020, display).max(0.0);
    if yd <= 0.0 {
        return [0.0; 3];
    }
    let gamma = hlg_system_gamma(lw);
    let factor = (yd / lw).powf((1.0 - gamma) / gamma) / lw;
    display.map(|c| hlg_oetf((c * factor).clamp(0.0, 1.0)))
}

#[must_use]
pub fn luminance(primaries: Primaries, rgb: Rgb) -> f64 {
    let m = primaries.to_xyz();
    m[1][0] * rgb[0] + m[1][1] * rgb[1] + m[1][2] * rgb[2]
}

// ---------------------------------------------------------------------------------------------
// BT.2390 EETF (applied in the PQ domain on luminance), used for SDR / limited-headroom output.

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Eetf {
    pub source_peak_nits: f64,
    pub target_peak_nits: f64,
}

impl Eetf {
    #[must_use]
    pub fn apply_nits(self, nits: f64) -> f64 {
        let src_max = pq_inverse_eotf(self.source_peak_nits);
        if self.target_peak_nits >= self.source_peak_nits {
            return nits;
        }
        let e1 = pq_inverse_eotf(nits) / src_max;
        let max_lum = pq_inverse_eotf(self.target_peak_nits) / src_max;
        let ks = 1.5 * max_lum - 0.5;
        let e2 = if e1 < ks {
            e1
        } else {
            let t = (e1 - ks) / (1.0 - ks);
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * ks + (t3 - 2.0 * t2 + t) * (1.0 - ks) + (-2.0 * t3 + 3.0 * t2) * max_lum
        };
        pq_eotf_nits((e2 * src_max).clamp(0.0, 1.0))
    }

    /// Tone-maps relative linear Rec.2020 by scaling RGB with the luminance ratio (hue-preserving).
    #[must_use]
    pub fn apply_relative(self, rgb: Rgb) -> Rgb {
        let y = luminance(Primaries::Rec2020, rgb).max(0.0) * REFERENCE_WHITE_NITS;
        if y <= 0.0 {
            return rgb;
        }
        let ratio = self.apply_nits(y) / y;
        rgb.map(|c| c * ratio)
    }
}

/// Brings negative components back into gamut by desaturating towards luminance, then clips.
#[must_use]
pub fn soft_clip(primaries: Primaries, rgb: Rgb) -> Rgb {
    let y = luminance(primaries, rgb).clamp(0.0, 1.0);
    let min = rgb.iter().copied().fold(f64::INFINITY, f64::min);
    let rgb = if min < 0.0 && y > min {
        let t = y / (y - min);
        rgb.map(|c| y + (c - y) * t)
    } else {
        rgb
    };
    rgb.map(|c| c.clamp(0.0, 1.0))
}

// ---------------------------------------------------------------------------------------------
// CIELAB / ΔE2000 (D65 reference white, relative scale: Y = 1.0 at reference white).

#[must_use]
pub fn xyz_to_lab(xyz: Rgb) -> Rgb {
    let white = mul_vec(&Primaries::Srgb.to_xyz(), [1.0, 1.0, 1.0]);
    let f = |t: f64| {
        let d = 6.0 / 29.0;
        if t > d * d * d { t.cbrt() } else { t / (3.0 * d * d) + 4.0 / 29.0 }
    };
    let (fx, fy, fz) = (f(xyz[0] / white[0]), f(xyz[1] / white[1]), f(xyz[2] / white[2]));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

#[must_use]
pub fn lab_from_linear(primaries: Primaries, rgb: Rgb) -> Rgb {
    xyz_to_lab(mul_vec(&primaries.to_xyz(), rgb))
}

/// CIEDE2000 colour difference (Sharma, Wu, Dalal 2005).
#[must_use]
pub fn delta_e2000(lab1: Rgb, lab2: Rgb) -> f64 {
    use std::f64::consts::PI;
    let (l1, a1, b1) = (lab1[0], lab1[1], lab1[2]);
    let (l2, a2, b2) = (lab2[0], lab2[1], lab2[2]);
    let c1 = a1.hypot(b1);
    let c2 = a2.hypot(b2);
    let c_bar = (c1 + c2) / 2.0;
    let c_bar7 = c_bar.powi(7);
    let g = 0.5 * (1.0 - (c_bar7 / (c_bar7 + 25f64.powi(7))).sqrt());
    let a1p = a1 * (1.0 + g);
    let a2p = a2 * (1.0 + g);
    let c1p = a1p.hypot(b1);
    let c2p = a2p.hypot(b2);
    let hue = |b: f64, a: f64| {
        if a == 0.0 && b == 0.0 {
            0.0
        } else {
            let h = b.atan2(a).to_degrees();
            if h < 0.0 { h + 360.0 } else { h }
        }
    };
    let h1p = hue(b1, a1p);
    let h2p = hue(b2, a2p);
    let dlp = l2 - l1;
    let dcp = c2p - c1p;
    let dhp = if c1p * c2p == 0.0 {
        0.0
    } else if (h2p - h1p).abs() <= 180.0 {
        h2p - h1p
    } else if h2p - h1p > 180.0 {
        h2p - h1p - 360.0
    } else {
        h2p - h1p + 360.0
    };
    let d_hp = 2.0 * (c1p * c2p).sqrt() * (dhp.to_radians() / 2.0).sin();
    let lbp = (l1 + l2) / 2.0;
    let cbp = (c1p + c2p) / 2.0;
    let hbp = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };
    let t = 1.0 - 0.17 * (hbp - 30.0).to_radians().cos()
        + 0.24 * (2.0 * hbp).to_radians().cos()
        + 0.32 * (3.0 * hbp + 6.0).to_radians().cos()
        - 0.20 * (4.0 * hbp - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((hbp - 275.0) / 25.0).powi(2)).exp();
    let cbp7 = cbp.powi(7);
    let rc = 2.0 * (cbp7 / (cbp7 + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (lbp - 50.0).powi(2) / (20.0 + (lbp - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * cbp;
    let sh = 1.0 + 0.015 * cbp * t;
    let rt = -(2.0 * d_theta * PI / 180.0).sin() * rc;
    ((dlp / sl).powi(2) + (dcp / sc).powi(2) + (d_hp / sh).powi(2) + rt * (dcp / sc) * (d_hp / sh)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_matrix_matches_iec_61966() {
        let m = Primaries::Srgb.to_xyz();
        assert!((m[0][0] - 0.4124).abs() < 1e-3);
        assert!((m[1][1] - 0.7152).abs() < 1e-3);
        assert!((m[2][2] - 0.9505).abs() < 1e-3);
    }

    #[test]
    fn pq_round_trips_and_hits_reference_points() {
        for nits in [0.005, 1.0, 100.0, 203.0, 1000.0, 10_000.0] {
            let back = pq_eotf_nits(pq_inverse_eotf(nits));
            assert!((back - nits).abs() / nits < 1e-9, "{nits} -> {back}");
        }
        // BT.2408: 203 cd/m² ≈ 58 % PQ.
        assert!((pq_inverse_eotf(203.0) - 0.5807).abs() < 1e-3);
    }

    #[test]
    fn hlg_reference_white_is_203_nits_at_75_percent() {
        let nits = hlg_to_display_nits([0.75; 3], HLG_NOMINAL_PEAK_NITS)[1];
        assert!((nits - 203.0).abs() < 2.0, "{nits}");
        let back = display_nits_to_hlg([nits; 3], HLG_NOMINAL_PEAK_NITS);
        assert!((back[0] - 0.75).abs() < 1e-9);
    }

    #[test]
    fn ciede2000_matches_sharma_reference_pairs() {
        // Pairs 1, 7 and 17 of the Sharma et al. test data.
        let cases = [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
        ];
        for (a, b, expected) in cases {
            assert!((delta_e2000(a, b) - expected).abs() < 1e-4);
        }
    }

    #[test]
    fn eetf_is_identity_below_knee_and_bounded() {
        let eetf = Eetf { source_peak_nits: 1000.0, target_peak_nits: 203.0 };
        assert!((eetf.apply_nits(10.0) - 10.0).abs() < 1e-9);
        assert!(eetf.apply_nits(1000.0) <= 203.0 + 1e-6);
        let mut last = 0.0;
        for i in 1..=1000 {
            let v = eetf.apply_nits(f64::from(i));
            assert!(v >= last);
            last = v;
        }
    }
}
