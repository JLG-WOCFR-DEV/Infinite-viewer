//! How a fixture stores colour: its primaries, its transfer function and its sample type.
//!
//! Every conversion here is the reference the decoders are measured against, so it stays in f64 and reuses
//! `color-core` wherever that crate already has the formula.

use atlas_color_core::matrix::{IDENTITY, Mat3, Rgb, invert, mul, mul_vec};
use atlas_color_core::primaries::{D65_XY, Primaries, conversion, xy_to_xyz};
use atlas_color_core::transfer::{
    HLG_NOMINAL_PEAK_NITS, REFERENCE_WHITE_NITS, SignalTransfer, display_nits_to_hlg, pq_eotf_nits,
    pq_inverse_eotf, srgb_eotf, srgb_oetf,
};
use half::f16;
use serde::Serialize;

use crate::FixtureError;

/// `ProPhoto` RGB (ROMM RGB, ISO 22028-2) red, green and blue chromaticities. Its white is D50.
const PRO_PHOTO_XY: [[f64; 2]; 3] = [[0.7347, 0.2653], [0.1596, 0.8404], [0.0366, 0.0001]];
/// The ICC profile connection space white (D50), as CIE XYZ.
const ICC_D50_XYZ: Rgb = [0.9642, 1.0, 0.8249];
/// Bradford cone response matrix, the chromatic adaptation ICC matrix-shaper profiles use.
const BRADFORD: Mat3 = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

/// Primaries a fixture is authored in. `ProPhoto` is not a `color-core` [`Primaries`] yet: P2.1 adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SourcePrimaries {
    Srgb,
    DisplayP3,
    Rec2020,
    ProPhoto,
}

impl SourcePrimaries {
    /// Linear RGB in these primaries → linear Rec.2020 (D65), the working space.
    ///
    /// # Errors
    ///
    /// Returns [`FixtureError::Matrix`] when a primaries matrix is singular, which the constants never are.
    pub fn to_working(self) -> Result<Mat3, FixtureError> {
        Ok(match self {
            Self::Srgb => conversion(Primaries::Srgb, Primaries::Rec2020),
            Self::DisplayP3 => conversion(Primaries::DisplayP3, Primaries::Rec2020),
            Self::Rec2020 => IDENTITY,
            Self::ProPhoto => {
                let to_xyz_d50 = rgb_to_xyz(PRO_PHOTO_XY, ICC_D50_XYZ)?;
                let adapt = bradford(ICC_D50_XYZ, xy_to_xyz(D65_XY))?;
                mul(&Primaries::Rec2020.xyz_to_rgb(), &mul(&adapt, &to_xyz_d50))
            }
        })
    }
}

/// Linear RGB → XYZ for arbitrary chromaticities and white, normalised so that white maps to `white`.
fn rgb_to_xyz(xy: [[f64; 2]; 3], white: Rgb) -> Result<Mat3, FixtureError> {
    let [red, green, blue] = xy.map(xy_to_xyz);
    let columns = [
        [red[0], green[0], blue[0]],
        [red[1], green[1], blue[1]],
        [red[2], green[2], blue[2]],
    ];
    let scale = mul_vec(&invert(&columns).ok_or(FixtureError::Matrix)?, white);
    Ok(columns.map(|row| [row[0] * scale[0], row[1] * scale[1], row[2] * scale[2]]))
}

/// Bradford adaptation of XYZ from the `from` white to the `to` white.
fn bradford(from: Rgb, to: Rgb) -> Result<Mat3, FixtureError> {
    let (source, target) = (mul_vec(&BRADFORD, from), mul_vec(&BRADFORD, to));
    let gain = [
        [target[0] / source[0], 0.0, 0.0],
        [0.0, target[1] / source[1], 0.0],
        [0.0, 0.0, target[2] / source[2]],
    ];
    Ok(mul(
        &invert(&BRADFORD).ok_or(FixtureError::Matrix)?,
        &mul(&gain, &BRADFORD),
    ))
}

/// Transfer function between the stored signal and relative linear light (1.0 = 203 cd/m² for PQ and HLG, SDR
/// reference white otherwise).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "gamma")]
pub enum Transfer {
    Srgb,
    /// A pure power law, as an ICC `curv` with one entry stores it.
    Gamma(f64),
    Linear,
    Pq,
    /// BT.2100 HLG on the 1000 cd/m² reference display. Only for Rec.2020 fixtures.
    Hlg,
}

impl Transfer {
    /// Relative linear light → signal.
    #[must_use]
    pub fn encode(self, linear: Rgb) -> Rgb {
        match self {
            Self::Srgb => linear.map(srgb_oetf),
            Self::Gamma(gamma) => linear.map(|v| v.max(0.0).powf(gamma.recip())),
            Self::Linear => linear,
            Self::Pq => linear.map(|v| pq_inverse_eotf(v * REFERENCE_WHITE_NITS)),
            Self::Hlg => display_nits_to_hlg(linear.map(|v| v * REFERENCE_WHITE_NITS), HLG_NOMINAL_PEAK_NITS),
        }
    }

    /// Signal → relative linear light.
    #[must_use]
    pub fn decode(self, signal: Rgb) -> Rgb {
        match self {
            Self::Srgb => signal.map(srgb_eotf),
            Self::Gamma(gamma) => signal.map(|v| v.max(0.0).powf(gamma)),
            Self::Linear => signal,
            Self::Pq => signal.map(|v| pq_eotf_nits(v) / REFERENCE_WHITE_NITS),
            Self::Hlg => SignalTransfer::Hlg.to_linear(Primaries::Rec2020, signal),
        }
    }
}

/// How samples are stored in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SampleType {
    U8,
    U16,
    F16,
    F32,
}

impl SampleType {
    /// Bits per sample.
    #[must_use]
    pub const fn bits(self) -> u8 {
        match self {
            Self::U8 => 8,
            Self::U16 | Self::F16 => 16,
            Self::F32 => 32,
        }
    }

    /// The value the file stores for `signal`, as f64. Integer types refuse a signal outside [0, 1].
    ///
    /// # Errors
    ///
    /// Returns [`FixtureError::SignalOutOfRange`] for an integer sample outside [0, 1].
    pub fn quantise(self, signal: f64) -> Result<f64, FixtureError> {
        let integer = |max: f64| {
            if (0.0..=1.0).contains(&signal) {
                Ok((signal * max).round() / max)
            } else {
                Err(FixtureError::SignalOutOfRange(signal))
            }
        };
        match self {
            Self::U8 => integer(f64::from(u8::MAX)),
            Self::U16 => integer(f64::from(u16::MAX)),
            Self::F16 => Ok(f16::from_f64(signal).to_f64()),
            #[allow(
                clippy::cast_possible_truncation,
                reason = "rounding to the stored f32 is the point"
            )]
            Self::F32 => Ok(f64::from(signal as f32)),
        }
    }
}
