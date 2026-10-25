//! RGB primaries with known chromaticities, and conversions between them through CIE XYZ.

#![allow(
    clippy::suboptimal_flops,
    reason = "reference math keeps the published formula order so it can be checked against the standards"
)]

use serde::{Deserialize, Serialize};

use crate::ColorPrimaries;
use crate::matrix::{IDENTITY, Mat3, Rgb, invert, mul, mul_vec};

/// D65 white point, xy chromaticity.
pub const D65_XY: [f64; 2] = [0.3127, 0.3290];

/// Primaries the colour math can compute with.
///
/// Unlike [`ColorPrimaries`], which describes what a file declares, this type has no `Unknown` value: a decoder
/// resolves or assumes primaries before converting pixels.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Primaries {
    /// BT.709 / sRGB (IEC 61966-2-1).
    Srgb,
    /// Display P3 (SMPTE EG 432-1, D65).
    DisplayP3,
    /// BT.2020 / BT.2100.
    Rec2020,
}

impl Primaries {
    /// Maps an ITU-T H.273 colour primaries code point.
    #[must_use]
    pub const fn from_cicp(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Srgb),
            9 => Some(Self::Rec2020),
            12 => Some(Self::DisplayP3),
            _ => None,
        }
    }

    /// xy chromaticities of red, green, blue and the white point.
    #[must_use]
    pub const fn chromaticities(self) -> [[f64; 2]; 4] {
        match self {
            Self::Srgb => [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060], D65_XY],
            Self::DisplayP3 => [[0.680, 0.320], [0.265, 0.690], [0.150, 0.060], D65_XY],
            Self::Rec2020 => [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046], D65_XY],
        }
    }

    /// Linear RGB → CIE XYZ, normalised so that white has Y = 1.
    #[must_use]
    pub fn rgb_to_xyz(self) -> Mat3 {
        let [red, green, blue, white] = self.chromaticities();
        let (red, green, blue) = (xy_to_xyz(red), xy_to_xyz(green), xy_to_xyz(blue));
        let m = [
            [red[0], green[0], blue[0]],
            [red[1], green[1], blue[1]],
            [red[2], green[2], blue[2]],
        ];
        // The chromaticities above are linearly independent, so `m` always has an inverse (tested); the identity
        // fallback only keeps this function total.
        let scale = mul_vec(&invert(&m).unwrap_or(IDENTITY), xy_to_xyz(white));
        m.map(|row| [row[0] * scale[0], row[1] * scale[1], row[2] * scale[2]])
    }

    /// CIE XYZ → linear RGB, the inverse of [`Self::rgb_to_xyz`].
    #[must_use]
    pub fn xyz_to_rgb(self) -> Mat3 {
        invert(&self.rgb_to_xyz()).unwrap_or(IDENTITY)
    }

    /// Relative luminance (CIE Y) of linear RGB in these primaries.
    #[must_use]
    pub fn luminance(self, rgb: Rgb) -> f64 {
        let y = self.rgb_to_xyz()[1];
        y[0] * rgb[0] + y[1] * rgb[1] + y[2] * rgb[2]
    }
}

impl TryFrom<ColorPrimaries> for Primaries {
    type Error = ColorPrimaries;

    /// Fails with the original value for [`ColorPrimaries::Unknown`].
    fn try_from(value: ColorPrimaries) -> Result<Self, Self::Error> {
        match value {
            ColorPrimaries::Srgb => Ok(Self::Srgb),
            ColorPrimaries::DisplayP3 => Ok(Self::DisplayP3),
            ColorPrimaries::Rec2020 => Ok(Self::Rec2020),
            ColorPrimaries::Unknown => Err(value),
        }
    }
}

impl From<Primaries> for ColorPrimaries {
    fn from(value: Primaries) -> Self {
        match value {
            Primaries::Srgb => Self::Srgb,
            Primaries::DisplayP3 => Self::DisplayP3,
            Primaries::Rec2020 => Self::Rec2020,
        }
    }
}

/// Matrix converting linear RGB in `from` primaries to linear RGB in `to` primaries. The result is unclamped:
/// colours outside the `to` gamut keep negative or greater-than-one components.
#[must_use]
pub fn conversion(from: Primaries, to: Primaries) -> Mat3 {
    mul(&to.xyz_to_rgb(), &from.rgb_to_xyz())
}

/// CIE XYZ of an xy chromaticity at Y = 1.
#[must_use]
pub fn xy_to_xyz(xy: [f64; 2]) -> Rgb {
    [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]]
}
