//! HDR → SDR and limited-headroom output: the BT.2390 EETF and a gamut soft clip.

#![allow(
    clippy::suboptimal_flops,
    reason = "reference math keeps the published formula order so it can be checked against the standards"
)]

use serde::{Deserialize, Serialize};

use crate::matrix::Rgb;
use crate::primaries::Primaries;
use crate::transfer::{REFERENCE_WHITE_NITS, pq_eotf_nits, pq_inverse_eotf};

/// BT.2390 electro-electrical transfer function, applied in the PQ domain on luminance.
///
/// It is the identity below the knee and compresses highlights smoothly into the target peak. Applied to
/// luminance with RGB scaled by the same ratio, it preserves hue, unlike the per-channel
/// [`crate::ToneMapIntent::PreserveHighlights`] reference.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Bt2390Eetf {
    source_peak_nits: f64,
    target_peak_nits: f64,
}

impl Bt2390Eetf {
    /// Returns `None` unless both peaks are finite and positive.
    #[must_use]
    pub fn new(source_peak_nits: f64, target_peak_nits: f64) -> Option<Self> {
        let valid = |nits: f64| nits.is_finite() && nits > 0.0;
        (valid(source_peak_nits) && valid(target_peak_nits)).then_some(Self {
            source_peak_nits,
            target_peak_nits,
        })
    }

    #[must_use]
    pub const fn source_peak_nits(self) -> f64 {
        self.source_peak_nits
    }

    #[must_use]
    pub const fn target_peak_nits(self) -> f64 {
        self.target_peak_nits
    }

    /// Maps absolute luminance in cd/m². The identity when the target peak is at least the source peak.
    #[must_use]
    pub fn apply_nits(self, nits: f64) -> f64 {
        if self.target_peak_nits >= self.source_peak_nits {
            return nits;
        }
        let source_max = pq_inverse_eotf(self.source_peak_nits);
        let e1 = pq_inverse_eotf(nits) / source_max;
        let max_lum = pq_inverse_eotf(self.target_peak_nits) / source_max;
        let ks = 1.5 * max_lum - 0.5;
        let e2 = if e1 < ks {
            e1
        } else {
            let t = (e1 - ks) / (1.0 - ks);
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * ks
                + (t3 - 2.0 * t2 + t) * (1.0 - ks)
                + (-2.0 * t3 + 3.0 * t2) * max_lum
        };
        pq_eotf_nits((e2 * source_max).clamp(0.0, 1.0))
    }

    /// Tone-maps relative linear Rec.2020 (1.0 = 203 cd/m²) by scaling RGB with the luminance ratio.
    #[must_use]
    pub fn apply_relative(self, rgb: Rgb) -> Rgb {
        let y = Primaries::Rec2020.luminance(rgb).max(0.0) * REFERENCE_WHITE_NITS;
        if y <= 0.0 {
            return rgb;
        }
        let ratio = self.apply_nits(y) / y;
        rgb.map(|c| c * ratio)
    }
}

/// Brings negative components back into gamut by desaturating towards luminance, then clips to [0, 1].
#[must_use]
pub fn soft_clip(primaries: Primaries, rgb: Rgb) -> Rgb {
    let y = primaries.luminance(rgb).clamp(0.0, 1.0);
    let min = rgb.iter().copied().fold(f64::INFINITY, f64::min);
    let rgb = if min < 0.0 && y > min {
        let t = y / (y - min);
        rgb.map(|c| y + (c - y) * t)
    } else {
        rgb
    };
    rgb.map(|c| c.clamp(0.0, 1.0))
}
