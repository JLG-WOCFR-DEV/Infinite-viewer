//! Transfer functions in f64 reference precision. Signals are in [0, 1]. "Relative" linear light uses the
//! working-space scale, where 1.0 is SDR reference white (203 cd/m², BT.2408); "nits" means cd/m².

#![allow(
    clippy::suboptimal_flops,
    reason = "reference math keeps the published formula order so it can be checked against the standards"
)]

use serde::{Deserialize, Serialize};

use crate::matrix::{Rgb, mul_vec};
use crate::primaries::{Primaries, conversion};

/// Reference white of the working space, in cd/m² (BT.2408).
pub const REFERENCE_WHITE_NITS: f64 = 203.0;
/// scRGB defines 1.0 as 80 cd/m².
pub const SCRGB_UNIT_NITS: f64 = 80.0;
/// Nominal peak of the HLG reference display (BT.2100, BT.2408).
pub const HLG_NOMINAL_PEAK_NITS: f64 = 1000.0;

/// sRGB EOTF (IEC 61966-2-1), mirrored for negative values so extended-range signals survive.
#[must_use]
pub fn srgb_eotf(v: f64) -> f64 {
    let a = v.abs();
    let l = if a <= 0.040_45 {
        a / 12.92
    } else {
        ((a + 0.055) / 1.055).powf(2.4)
    };
    l.copysign(v)
}

/// Inverse of [`srgb_eotf`], mirrored for negative values.
#[must_use]
pub fn srgb_oetf(l: f64) -> f64 {
    let a = l.abs();
    let v = if a <= 0.003_130_8 {
        a * 12.92
    } else {
        1.055 * a.powf(1.0 / 2.4) - 0.055
    };
    v.copysign(l)
}

const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 4096.0 * 128.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 4096.0 * 32.0;
const PQ_C3: f64 = 2392.0 / 4096.0 * 32.0;

/// PQ signal (SMPTE ST 2084) → absolute luminance in cd/m².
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
/// 0.5 − a·ln(4a).
const HLG_C: f64 = 0.559_910_73;

/// HLG OETF (BT.2100): normalised scene light → signal.
#[must_use]
pub fn hlg_oetf(scene: f64) -> f64 {
    let e = scene.max(0.0);
    if e <= 1.0 / 12.0 {
        (3.0 * e).sqrt()
    } else {
        HLG_A * (12.0 * e - HLG_B).ln() + HLG_C
    }
}

/// Inverse of [`hlg_oetf`]: signal → normalised scene light.
#[must_use]
pub fn hlg_inverse_oetf(v: f64) -> f64 {
    let v = v.max(0.0);
    if v <= 0.5 {
        v * v / 3.0
    } else {
        (((v - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// BT.2100 HLG system gamma for a display of nominal peak `peak_nits`.
#[must_use]
pub fn hlg_system_gamma(peak_nits: f64) -> f64 {
    1.2 + 0.42 * (peak_nits / 1000.0).log10()
}

/// HLG signal (Rec.2020 RGB) → display light in cd/m² on a `peak_nits` display, with the OOTF applied.
#[must_use]
pub fn hlg_to_display_nits(signal: Rgb, peak_nits: f64) -> Rgb {
    let scene = signal.map(hlg_inverse_oetf);
    let ys = Primaries::Rec2020.luminance(scene);
    let gain = peak_nits * ys.max(0.0).powf(hlg_system_gamma(peak_nits) - 1.0);
    scene.map(|c| c * gain)
}

/// Display light in cd/m² (Rec.2020) → HLG signal for a `peak_nits` display, with the inverse OOTF applied.
#[must_use]
pub fn display_nits_to_hlg(display: Rgb, peak_nits: f64) -> Rgb {
    let yd = Primaries::Rec2020.luminance(display).max(0.0);
    if yd <= 0.0 {
        return [0.0; 3];
    }
    let gamma = hlg_system_gamma(peak_nits);
    let factor = (yd / peak_nits).powf((1.0 - gamma) / gamma) / peak_nits;
    display.map(|c| hlg_oetf((c * factor).clamp(0.0, 1.0)))
}

/// Transfer characteristics the decoders convert from.
///
/// Unlike [`crate::TransferFunction`], which describes surfaces and outputs, this includes BT.1886 and has no
/// `Unknown` value.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum SignalTransfer {
    /// IEC 61966-2-1.
    Srgb,
    Linear,
    /// BT.1886 with a zero black level (gamma 2.4), as display-referred stills use BT.709-family code points.
    Bt1886,
    /// SMPTE ST 2084.
    Pq,
    /// BT.2100 HLG on the 1000 cd/m² reference display.
    Hlg,
}

impl SignalTransfer {
    /// Maps an ITU-T H.273 transfer characteristics code point.
    #[must_use]
    pub const fn from_cicp(code: u8) -> Option<Self> {
        match code {
            13 => Some(Self::Srgb),
            8 => Some(Self::Linear),
            1 | 6 | 14 | 15 => Some(Self::Bt1886),
            16 => Some(Self::Pq),
            18 => Some(Self::Hlg),
            _ => None,
        }
    }

    /// Signal in [0, 1] → relative linear light in the source primaries, with 1.0 = 203 cd/m² for PQ and HLG.
    ///
    /// The HLG OOTF is defined on Rec.2020 luminance, so other primaries are converted to Rec.2020 and back.
    #[must_use]
    pub fn to_linear(self, primaries: Primaries, rgb: Rgb) -> Rgb {
        match self {
            Self::Srgb => rgb.map(srgb_eotf),
            Self::Linear => rgb,
            Self::Bt1886 => rgb.map(|v| v.max(0.0).powf(2.4)),
            Self::Pq => rgb.map(|v| pq_eotf_nits(v) / REFERENCE_WHITE_NITS),
            Self::Hlg => {
                let rec2020 = mul_vec(&conversion(primaries, Primaries::Rec2020), rgb);
                let nits = hlg_to_display_nits(rec2020, HLG_NOMINAL_PEAK_NITS);
                mul_vec(
                    &conversion(Primaries::Rec2020, primaries),
                    nits.map(|c| c / REFERENCE_WHITE_NITS),
                )
            }
        }
    }
}
