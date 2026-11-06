use atlas_color_core::{ColorDescription, ColorPrimaries, DynamicRange, PixelFormat, TransferFunction};
use half::f16;

use crate::REFERENCE_WHITE_NITS;
use crate::encoding::{SourceEncoding, positive_finite};
use crate::error::ContractError;
use crate::gain_map::GainMap;
use crate::samples::SampleBuffer;

/// Channels per working-space pixel: straight-alpha RGBA.
const CHANNELS: usize = 4;

/// One decoded still image in the working space.
///
/// `pixels` is straight-alpha RGBA f16 in linear Rec.2020 (D65), unclamped, with 1.0 = 203 cd/m². Values above
/// 1.0 are highlights; negative values carry colours outside Rec.2020. When a gain map is present, `pixels` hold
/// the base rendition.
///
/// Construction checks dimensions, sample count and the working description, but not every pixel: scanning a
/// 100 MP image would cost more than the decode-side guarantee it adds. Decoders must not emit NaN.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedImage {
    width: u32,
    height: u32,
    pixels: SampleBuffer,
    source: SourceEncoding,
    working: ColorDescription,
    gain_map: Option<GainMap>,
}

impl DecodedImage {
    /// Texture format the renderer uploads `pixels` into.
    pub const PIXEL_FORMAT: PixelFormat = PixelFormat::Rgba16Float;

    /// # Errors
    ///
    /// Returns a [`ContractError`] for a zero dimension, a pixel count that does not match the dimensions, or a
    /// working description that is not linear Rec.2020 with 203 cd/m² reference white.
    pub fn new(
        width: u32,
        height: u32,
        pixels: impl Into<SampleBuffer>,
        source: SourceEncoding,
        working: ColorDescription,
        gain_map: Option<GainMap>,
    ) -> Result<Self, ContractError> {
        let pixels = pixels.into();
        let expected = sample_count("image", width, height, CHANNELS)?;
        if pixels.len() != expected {
            return Err(ContractError::SampleCount {
                what: "image",
                expected,
                actual: pixels.len(),
            });
        }
        let working = working
            .validate()
            .map_err(|error| ContractError::WorkingDescription(error.to_string()))?;
        let reference_white_matches = working
            .reference_white_nits
            .is_some_and(|nits| (nits - REFERENCE_WHITE_NITS).abs() <= f32::EPSILON * REFERENCE_WHITE_NITS);
        if working.primaries != ColorPrimaries::Rec2020
            || working.transfer != TransferFunction::Linear
            || !reference_white_matches
        {
            return Err(ContractError::WorkingSpace);
        }
        Ok(Self {
            width,
            height,
            pixels,
            source,
            working,
            gain_map,
        })
    }

    /// Working description for content whose brightest value is `peak_relative` times reference white.
    ///
    /// Content up to reference white is SDR with headroom 1.0; brighter content is HDR with that headroom.
    ///
    /// # Errors
    ///
    /// Returns a [`ContractError`] when `peak_relative` is not finite and positive.
    pub fn working_description(peak_relative: f32) -> Result<ColorDescription, ContractError> {
        positive_finite("relative peak", f64::from(peak_relative))?;
        let headroom = peak_relative.max(1.0);
        Ok(ColorDescription {
            primaries: ColorPrimaries::Rec2020,
            transfer: TransferFunction::Linear,
            dynamic_range: if headroom > 1.0 {
                DynamicRange::Hdr
            } else {
                DynamicRange::Sdr
            },
            reference_white_nits: Some(REFERENCE_WHITE_NITS),
            maximum_luminance_nits: Some(REFERENCE_WHITE_NITS * headroom),
            hdr_headroom: Some(headroom),
        })
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub fn pixels(&self) -> &[f16] {
        &self.pixels
    }

    /// Gives the pixels to the uploader, without a copy unless they live in shared memory.
    #[must_use]
    pub fn into_pixels(self) -> Vec<f16> {
        self.pixels.into_vec()
    }

    #[must_use]
    pub const fn source(&self) -> &SourceEncoding {
        &self.source
    }

    #[must_use]
    pub const fn working(&self) -> &ColorDescription {
        &self.working
    }

    #[must_use]
    pub const fn gain_map(&self) -> Option<&GainMap> {
        self.gain_map.as_ref()
    }

    /// The pixels as the output pass will show them on a display of `display_headroom` (log2): the CPU reference
    /// the renderer is measured against. `None` without a gain map.
    #[must_use]
    pub fn with_gain_map_applied(&self, display_headroom: f64) -> Option<Vec<f16>> {
        let gain_map = self.gain_map.as_ref()?;
        Some(gain_map.apply(&self.pixels, self.width, self.height, display_headroom))
    }

    /// Size of `pixels` in bytes.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.pixels.len() * size_of::<f16>()
    }

    /// RGBA at `(x, y)`, or `None` outside the image.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[f32; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let row = usize::try_from(y)
            .ok()?
            .checked_mul(usize::try_from(self.width).ok()?)?;
        let start = row.checked_add(usize::try_from(x).ok()?)?.checked_mul(CHANNELS)?;
        let rgba = self.pixels.get(start..start + CHANNELS)?;
        Some([
            rgba[0].to_f32(),
            rgba[1].to_f32(),
            rgba[2].to_f32(),
            rgba[3].to_f32(),
        ])
    }
}

/// `width × height × channels`, rejecting zero dimensions and overflow.
pub fn sample_count(
    what: &'static str,
    width: u32,
    height: u32,
    channels: usize,
) -> Result<usize, ContractError> {
    if width == 0 || height == 0 {
        return Err(ContractError::ZeroDimension { what, width, height });
    }
    let too_large = ContractError::TooLarge {
        what,
        width,
        height,
        channels,
    };
    let width_samples = usize::try_from(width).map_err(|_| too_large.clone())?;
    let height_samples = usize::try_from(height).map_err(|_| too_large.clone())?;
    width_samples
        .checked_mul(height_samples)
        .and_then(|pixels| pixels.checked_mul(channels))
        .ok_or(too_large)
}
