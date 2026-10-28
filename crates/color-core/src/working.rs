//! Conversions from a source's declared colour into the v2 working space (ADR 0035): linear Rec.2020 (D65),
//! unclamped, with 1.0 = 203 cd/m².
//!
//! Two kinds of source colour are computed here, in f64 and without clipping:
//!
//! - [`SignalColor`]: known primaries (or chromaticities) and a known transfer, as CICP code points, a PNG `sRGB`
//!   chunk, `OpenEXR` `chromaticities` or a format default declare them;
//! - [`MatrixShaper`]: an ICC matrix-shaper profile, three tone curves and three colorants in the D50 connection
//!   space. Values outside the working gamut keep negative components instead of being clipped.
//!
//! ICC profiles built on lookup tables need a colour management system and are converted outside this crate.

#![allow(
    clippy::suboptimal_flops,
    reason = "reference math keeps the published formula order so it can be checked against the standards"
)]

use crate::adaptation::{ICC_D50_XYZ, bradford, rgb_to_xyz_for};
use crate::matrix::{IDENTITY, Mat3, Rgb, mul, mul_vec};
use crate::primaries::{D65_XY, Primaries, conversion, xy_to_xyz};
use crate::tone_curve::ToneCurve;
use crate::transfer::{
    HLG_NOMINAL_PEAK_NITS, REFERENCE_WHITE_NITS, SignalTransfer, hlg_inverse_oetf, hlg_system_gamma,
    pq_eotf_nits, srgb_eotf,
};

/// Primaries of the working space.
pub const WORKING_PRIMARIES: Primaries = Primaries::Rec2020;

/// Linear RGB in `primaries` → working space.
#[must_use]
pub fn from_primaries(primaries: Primaries) -> Mat3 {
    if primaries == WORKING_PRIMARIES {
        IDENTITY
    } else {
        conversion(primaries, WORKING_PRIMARIES)
    }
}

/// Linear RGB with these red, green, blue and white xy chromaticities → working space. A white other than D65 is
/// adapted with Bradford.
///
/// Returns `None` for chromaticities [`rgb_to_xyz_for`] refuses.
#[must_use]
pub fn from_chromaticities(chromaticities: [[f64; 2]; 4]) -> Option<Mat3> {
    let to_xyz = rgb_to_xyz_for(chromaticities)?;
    let adapt = bradford(xy_to_xyz(chromaticities[3]), xy_to_xyz(D65_XY))?;
    Some(mul(&WORKING_PRIMARIES.xyz_to_rgb(), &mul(&adapt, &to_xyz)))
}

/// Linear RGB with these chromaticities → working space, without chromatic adaptation.
///
/// The colorimetry is absolute, so a white other than D65 keeps its tint. This is how `OpenEXR` defines its
/// `chromaticities` (scene-referred XYZ, `Imf::RGBtoXYZ`), and its test images depend on it: `XYZ.exr` stores the
/// absolute XYZ of the scene in `Rec709.exr`, under a nominal equal-energy white.
///
/// Returns `None` for chromaticities [`rgb_to_xyz_for`] refuses.
#[must_use]
pub fn from_chromaticities_absolute(chromaticities: [[f64; 2]; 4]) -> Option<Mat3> {
    let to_xyz = rgb_to_xyz_for(chromaticities)?;
    Some(mul(&WORKING_PRIMARIES.xyz_to_rgb(), &to_xyz))
}

/// CIE XYZ in the ICC connection space (D50) → working space.
#[must_use]
pub fn from_icc_pcs() -> Mat3 {
    // Both whites are constants with positive cone responses, so the adaptation always exists (tested).
    let adapt = bradford(ICC_D50_XYZ, xy_to_xyz(D65_XY)).unwrap_or(IDENTITY);
    mul(&WORKING_PRIMARIES.xyz_to_rgb(), &adapt)
}

/// A source with a known transfer and known primaries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignalColor {
    transfer: SignalTransfer,
    to_working: Mat3,
    /// Rec.2020 luminance coefficients, for the HLG OOTF.
    rec2020_luminance: Rgb,
}

impl SignalColor {
    /// Signals in `primaries` with `transfer`.
    #[must_use]
    pub fn new(primaries: Primaries, transfer: SignalTransfer) -> Self {
        Self::with_matrix(from_primaries(primaries), transfer)
    }

    /// Signals whose linear light converts to the working space with `to_working`, such as the result of
    /// [`from_chromaticities`].
    #[must_use]
    pub fn with_matrix(to_working: Mat3, transfer: SignalTransfer) -> Self {
        Self {
            transfer,
            to_working,
            rec2020_luminance: WORKING_PRIMARIES.rgb_to_xyz()[1],
        }
    }

    #[must_use]
    pub const fn transfer(&self) -> SignalTransfer {
        self.transfer
    }

    /// Linear light → working space, the matrix [`Self::to_working`] applies after the transfer.
    #[must_use]
    pub const fn matrix(&self) -> &Mat3 {
        &self.to_working
    }

    /// One channel's signal → linear light, when the transfer acts on each channel alone. `None` for HLG, whose OOTF
    /// depends on the pixel's luminance. `to_working` equals this on each channel followed by [`Self::matrix`].
    #[must_use]
    pub fn channel_to_linear(self, signal: f64) -> Option<f64> {
        match self.transfer {
            SignalTransfer::Srgb => Some(srgb_eotf(signal)),
            SignalTransfer::Linear => Some(signal),
            SignalTransfer::Bt1886 => Some(signal.max(0.0).powf(2.4)),
            SignalTransfer::Pq => Some(pq_eotf_nits(signal) / REFERENCE_WHITE_NITS),
            SignalTransfer::Hlg => None,
        }
    }

    /// Signal → working space: [`SignalTransfer::to_linear`] followed by the primaries conversion. For HLG in
    /// primaries other than Rec.2020, the scene light is converted to Rec.2020 before the OOTF, where
    /// `to_linear` converts the signal.
    #[must_use]
    pub fn to_working(self, signal: Rgb) -> Rgb {
        match self.transfer {
            SignalTransfer::Srgb => mul_vec(&self.to_working, signal.map(srgb_eotf)),
            SignalTransfer::Linear => mul_vec(&self.to_working, signal),
            SignalTransfer::Bt1886 => mul_vec(&self.to_working, signal.map(|v| v.max(0.0).powf(2.4))),
            SignalTransfer::Pq => mul_vec(
                &self.to_working,
                signal.map(|v| pq_eotf_nits(v) / REFERENCE_WHITE_NITS),
            ),
            SignalTransfer::Hlg => {
                // The working primaries are Rec.2020, where BT.2100 defines the OOTF: convert the scene light
                // first, then apply the system gamma on its luminance.
                let scene = mul_vec(&self.to_working, signal.map(hlg_inverse_oetf));
                let y = self.rec2020_luminance;
                let luminance = (y[0] * scene[0] + y[1] * scene[1] + y[2] * scene[2]).max(0.0);
                let gain = HLG_NOMINAL_PEAK_NITS
                    * luminance.powf(hlg_system_gamma(HLG_NOMINAL_PEAK_NITS) - 1.0)
                    / REFERENCE_WHITE_NITS;
                scene.map(|c| c * gain)
            }
        }
    }
}

/// An ICC matrix-shaper profile (ICC.1 F.3): per-channel tone curves, then the colorant matrix into the D50
/// connection space, then the working space.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixShaper {
    curves: [ToneCurve; 3],
    to_working: Mat3,
}

impl MatrixShaper {
    /// An RGB profile from its red, green and blue colorants (`rXYZ`, `gXYZ`, `bXYZ`, D50-adapted XYZ) and tone
    /// curves (`rTRC`, `gTRC`, `bTRC`).
    ///
    /// Returns `None` when a colorant is not finite or the colorants are linearly dependent.
    #[must_use]
    pub fn rgb(colorants: [Rgb; 3], curves: [ToneCurve; 3]) -> Option<Self> {
        if colorants.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let [red, green, blue] = colorants;
        let to_pcs = [
            [red[0], green[0], blue[0]],
            [red[1], green[1], blue[1]],
            [red[2], green[2], blue[2]],
        ];
        crate::matrix::invert(&to_pcs)?;
        Some(Self {
            curves,
            to_working: mul(&from_icc_pcs(), &to_pcs),
        })
    }

    /// A gray profile (`kTRC`) applied to gray samples expanded to RGB: the curve on each channel, and the
    /// connection space white mapped to the working white.
    #[must_use]
    pub fn gray(curve: ToneCurve) -> Self {
        Self {
            curves: [curve.clone(), curve.clone(), curve],
            to_working: IDENTITY,
        }
    }

    /// The tone curve of `channel` (0 red, 1 green, 2 blue), or `None` past the third channel.
    #[must_use]
    pub fn curve(&self, channel: usize) -> Option<&ToneCurve> {
        self.curves.get(channel)
    }

    /// Linear light → working space, the matrix [`Self::to_working`] applies after the curves.
    #[must_use]
    pub const fn matrix(&self) -> &Mat3 {
        &self.to_working
    }

    /// Signal → working space, unclamped.
    #[must_use]
    pub fn to_working(&self, signal: Rgb) -> Rgb {
        let [red, green, blue] = &self.curves;
        let linear = [red.eval(signal[0]), green.eval(signal[1]), blue.eval(signal[2])];
        mul_vec(&self.to_working, linear)
    }
}
