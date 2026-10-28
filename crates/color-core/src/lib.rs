use serde::{Deserialize, Serialize};
use thiserror::Error;

// f64 reference colour math for the v2 working space (ADR 0035): linear Rec.2020, 1.0 = 203 cd/m². Ported from
// the phase 0 fidelity spike. The V1 types and functions below are unchanged.
pub mod adaptation;
pub mod eetf;
pub mod lab;
pub mod matrix;
pub mod primaries;
pub mod tone_curve;
pub mod transfer;
pub mod working;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PixelFormat {
    Rgba8UnormSrgb,
    Bgra8UnormSrgb,
    Rgba16Float,
}

impl PixelFormat {
    #[must_use]
    pub const fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Rgba8UnormSrgb | Self::Bgra8UnormSrgb => 4,
            Self::Rgba16Float => 8,
        }
    }

    #[must_use]
    pub const fn preserves_extended_range(self) -> bool {
        matches!(self, Self::Rgba16Float)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ColorPrimaries {
    Srgb,
    DisplayP3,
    Rec2020,
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TransferFunction {
    Linear,
    Srgb,
    Pq,
    Hlg,
    Unknown,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DynamicRange {
    Sdr,
    Hdr,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ColorDescription {
    pub primaries: ColorPrimaries,
    pub transfer: TransferFunction,
    pub dynamic_range: DynamicRange,
    pub reference_white_nits: Option<f32>,
    pub maximum_luminance_nits: Option<f32>,
    pub hdr_headroom: Option<f32>,
}

impl ColorDescription {
    #[must_use]
    pub const fn extended_srgb_linear(reference_white_nits: f32, hdr_headroom: f32) -> Self {
        Self {
            primaries: ColorPrimaries::Srgb,
            transfer: TransferFunction::Linear,
            dynamic_range: DynamicRange::Hdr,
            reference_white_nits: Some(reference_white_nits),
            maximum_luminance_nits: Some(reference_white_nits * hdr_headroom),
            hdr_headroom: Some(hdr_headroom),
        }
    }

    /// Validates luminance and HDR metadata.
    ///
    /// # Errors
    ///
    /// Returns an error when a supplied value is not finite and positive, HDR headroom is below
    /// one, or maximum luminance is below reference white.
    pub fn validate(self) -> Result<Self, ColorError> {
        validate_optional_positive("reference white", self.reference_white_nits)?;
        validate_optional_positive("maximum luminance", self.maximum_luminance_nits)?;
        validate_optional_positive("HDR headroom", self.hdr_headroom)?;

        if self.dynamic_range == DynamicRange::Hdr
            && let Some(headroom) = self.hdr_headroom
            && headroom < 1.0
        {
            return Err(ColorError::HdrHeadroomBelowOne(headroom));
        }
        if let (Some(reference), Some(maximum)) = (self.reference_white_nits, self.maximum_luminance_nits)
            && maximum < reference
        {
            return Err(ColorError::MaximumBelowReference { reference, maximum });
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ToneMapIntent {
    PreserveHighlights,
    MatchDisplay,
    Clip,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToneMapParameters {
    pub exposure: f32,
    pub white_point: f32,
    pub intent: ToneMapIntent,
}

impl Default for ToneMapParameters {
    fn default() -> Self {
        Self {
            exposure: 1.0,
            white_point: 4.0,
            intent: ToneMapIntent::PreserveHighlights,
        }
    }
}

impl ToneMapParameters {
    /// Validates exposure and white-point parameters.
    ///
    /// # Errors
    ///
    /// Returns [`ColorError::InvalidToneMapParameter`] when either value is non-finite or not
    /// positive.
    pub fn validate(self) -> Result<Self, ColorError> {
        if !self.exposure.is_finite() || self.exposure <= 0.0 {
            return Err(ColorError::InvalidToneMapParameter {
                field: "exposure",
                value: self.exposure,
            });
        }
        if !self.white_point.is_finite() || self.white_point <= 0.0 {
            return Err(ColorError::InvalidToneMapParameter {
                field: "white point",
                value: self.white_point,
            });
        }
        Ok(self)
    }
}

#[derive(Debug, Error, Clone, PartialEq)]
pub enum ColorError {
    #[error("{field} must be finite and positive, received {value}")]
    InvalidPositiveValue { field: &'static str, value: f32 },
    #[error("maximum luminance {maximum} nits is below reference white {reference} nits")]
    MaximumBelowReference { reference: f32, maximum: f32 },
    #[error("HDR headroom must be at least 1.0, received {0}")]
    HdrHeadroomBelowOne(f32),
    #[error("tone-map {field} must be finite and positive, received {value}")]
    InvalidToneMapParameter { field: &'static str, value: f32 },
}

fn validate_optional_positive(field: &'static str, value: Option<f32>) -> Result<(), ColorError> {
    if let Some(value) = value
        && (!value.is_finite() || value <= 0.0)
    {
        return Err(ColorError::InvalidPositiveValue { field, value });
    }
    Ok(())
}

/// CPU reference used by fixtures; production rendering will use the equivalent shader path.
#[must_use]
pub fn tone_map_channel(value: f32, parameters: ToneMapParameters) -> f32 {
    let exposed = (value.max(0.0) * parameters.exposure).max(0.0);
    match parameters.intent {
        ToneMapIntent::Clip => exposed.min(1.0),
        ToneMapIntent::MatchDisplay => exposed / (1.0 + exposed),
        ToneMapIntent::PreserveHighlights => {
            let white_squared = parameters.white_point * parameters.white_point;
            ((exposed * (1.0 + exposed / white_squared)) / (1.0 + exposed)).min(1.0)
        }
    }
}

#[must_use]
pub fn linear_to_srgb(value: f32) -> f32 {
    let value = value.max(0.0);
    if value <= 0.003_130_8 {
        12.92 * value
    } else {
        1.055f32.mul_add(value.powf(1.0 / 2.4), -0.055)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ColorDescription, ColorError, PixelFormat, ToneMapIntent, ToneMapParameters, tone_map_channel,
    };

    #[test]
    fn rgba16_float_preserves_extended_values() {
        assert!(PixelFormat::Rgba16Float.preserves_extended_range());
        assert!(!PixelFormat::Rgba8UnormSrgb.preserves_extended_range());
        assert!(!PixelFormat::Bgra8UnormSrgb.preserves_extended_range());
    }

    #[test]
    fn hdr_description_rejects_invalid_headroom() {
        let result = ColorDescription::extended_srgb_linear(80.0, 0.5).validate();
        assert!(matches!(result, Err(ColorError::HdrHeadroomBelowOne(0.5))));
    }

    #[test]
    fn reference_tone_map_is_monotonic_and_bounded() {
        let parameters = ToneMapParameters {
            exposure: 1.0,
            white_point: 4.0,
            intent: ToneMapIntent::PreserveHighlights,
        };
        let samples = [0.0, 0.18, 1.0, 2.0, 4.0, 8.0].map(|value| tone_map_channel(value, parameters));
        assert!(samples.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(samples.iter().all(|value| (0.0..=1.0).contains(value)));
        assert!(samples[3] > samples[2]);
    }
}
