//! Per-display output transforms: parameters shared by the GPU path and the f64 CPU reference.

use crate::color::{self, Eetf, HLG_NOMINAL_PEAK_NITS, Primaries, REFERENCE_WHITE_NITS, Rgb, SCRGB_UNIT_NITS};

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum OutputTransform {
    /// Windows scRGB: linear Rec.709, 1.0 = 80 cd/m², unclamped (negative = wide gamut).
    ScRgb { sdr_white_nits: f64 },
    /// macOS EDR / extended linear Display P3: 1.0 = SDR white, values above 1 use headroom.
    ExtendedLinearP3 { tone_map: Option<Eetf> },
    /// BT.2100 PQ, Rec.2020; 1.0 working = 203 cd/m².
    Pq,
    /// BT.2100 HLG, Rec.2020, 1000 cd/m² nominal display.
    Hlg,
    /// SDR display (sRGB or Display P3 primaries, sRGB transfer), optional BT.2390 tone map.
    Sdr { primaries: Primaries, tone_map: Option<Eetf> },
}

impl OutputTransform {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ScRgb { .. } => "scRGB",
            Self::ExtendedLinearP3 { tone_map: None } => "extended-linear-display-p3",
            Self::ExtendedLinearP3 { tone_map: Some(_) } => "extended-linear-display-p3-tonemapped",
            Self::Pq => "pq-rec2020",
            Self::Hlg => "hlg-rec2020",
            Self::Sdr { primaries: Primaries::DisplayP3, tone_map: None } => "sdr-display-p3",
            Self::Sdr { primaries: Primaries::DisplayP3, tone_map: Some(_) } => "sdr-display-p3-bt2390",
            Self::Sdr { tone_map: None, .. } => "sdr-srgb",
            Self::Sdr { tone_map: Some(_), .. } => "sdr-srgb-bt2390",
        }
    }

    #[must_use]
    pub const fn output_primaries(self) -> Primaries {
        match self {
            Self::ScRgb { .. } => Primaries::Srgb,
            Self::ExtendedLinearP3 { .. } => Primaries::DisplayP3,
            Self::Pq | Self::Hlg => Primaries::Rec2020,
            Self::Sdr { primaries, .. } => primaries,
        }
    }

    /// (mode, linear scale, tone map) for the shader.
    #[must_use]
    pub fn shader_params(self) -> (u32, f64, Option<Eetf>) {
        match self {
            Self::ScRgb { sdr_white_nits } => (0, sdr_white_nits / SCRGB_UNIT_NITS, None),
            Self::ExtendedLinearP3 { tone_map } => (0, 1.0, tone_map),
            Self::Pq => (1, 1.0, None),
            Self::Hlg => (2, 1.0, None),
            Self::Sdr { tone_map, .. } => (3, 1.0, tone_map),
        }
    }

    /// CPU reference, f64 end to end.
    #[must_use]
    pub fn reference(self, working: Rgb) -> Rgb {
        let to_out = color::conversion(Primaries::Rec2020, self.output_primaries());
        let (_, scale, tone_map) = self.shader_params();
        let rgb = tone_map.map_or(working, |t| t.apply_relative(working));
        match self {
            Self::ScRgb { .. } | Self::ExtendedLinearP3 { .. } => color::mul_vec(&to_out, rgb).map(|c| c * scale),
            Self::Pq => rgb.map(|c| color::pq_inverse_eotf(c.max(0.0) * REFERENCE_WHITE_NITS)),
            Self::Hlg => color::display_nits_to_hlg(rgb.map(|c| c.max(0.0) * REFERENCE_WHITE_NITS), HLG_NOMINAL_PEAK_NITS),
            Self::Sdr { primaries, .. } => {
                color::soft_clip(primaries, color::mul_vec(&to_out, rgb).map(|c| c * scale)).map(color::srgb_oetf)
            }
        }
    }

    /// Inverse of the output encoding back to XYZ (relative, Y = 1 at 203 cd/m²) for ΔE / nits.
    #[must_use]
    pub fn decode_to_xyz(self, encoded: Rgb) -> Rgb {
        let linear_out: Rgb = match self {
            Self::ScRgb { sdr_white_nits } => encoded.map(|c| c * SCRGB_UNIT_NITS / sdr_white_nits),
            Self::ExtendedLinearP3 { .. } => encoded,
            Self::Pq => encoded.map(|c| color::pq_eotf_nits(c) / REFERENCE_WHITE_NITS),
            Self::Hlg => color::hlg_to_display_nits(encoded, HLG_NOMINAL_PEAK_NITS).map(|c| c / REFERENCE_WHITE_NITS),
            Self::Sdr { .. } => encoded.map(color::srgb_eotf),
        };
        color::mul_vec(&self.output_primaries().to_xyz(), linear_out)
    }
}
