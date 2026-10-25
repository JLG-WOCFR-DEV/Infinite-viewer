#![allow(
    clippy::suboptimal_flops,
    reason = "the gain formula keeps the ISO 21496-1 order so it can be checked against the standard"
)]

use atlas_color_core::matrix::Rgb;
use atlas_color_core::primaries::Primaries;
use half::f16;

use crate::encoding::{finite, positive_finite};
use crate::error::ContractError;
use crate::image::sample_count;

/// ISO 21496-1 parameters for one gain map channel. Gains are log2.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GainMapChannel {
    gain_min: f64,
    gain_max: f64,
    gamma: f64,
    base_offset: f64,
    alternate_offset: f64,
}

impl GainMapChannel {
    /// # Errors
    ///
    /// Returns a [`ContractError`] when a value is not finite, `gamma` is not positive, or `gain_min` exceeds
    /// `gain_max`.
    pub fn new(
        gain_min: f64,
        gain_max: f64,
        gamma: f64,
        base_offset: f64,
        alternate_offset: f64,
    ) -> Result<Self, ContractError> {
        finite("gain map minimum", gain_min)?;
        finite("gain map maximum", gain_max)?;
        positive_finite("gain map gamma", gamma)?;
        finite("base offset", base_offset)?;
        finite("alternate offset", alternate_offset)?;
        if gain_min > gain_max {
            return Err(ContractError::GainRange {
                min: gain_min,
                max: gain_max,
            });
        }
        Ok(Self {
            gain_min,
            gain_max,
            gamma,
            base_offset,
            alternate_offset,
        })
    }

    #[must_use]
    pub const fn gain_min(&self) -> f64 {
        self.gain_min
    }

    #[must_use]
    pub const fn gain_max(&self) -> f64 {
        self.gain_max
    }

    #[must_use]
    pub const fn gamma(&self) -> f64 {
        self.gamma
    }

    #[must_use]
    pub const fn base_offset(&self) -> f64 {
        self.base_offset
    }

    #[must_use]
    pub const fn alternate_offset(&self) -> f64 {
        self.alternate_offset
    }

    /// Linear gain applied to one base channel, then offset, for an encoded sample and a headroom weight.
    fn apply(&self, base: f64, encoded: f64, weight: f64) -> f64 {
        let encoded = encoded.clamp(0.0, 1.0);
        let log_gain = self.gain_min + (self.gain_max - self.gain_min) * encoded.powf(1.0 / self.gamma);
        (base + self.base_offset) * (log_gain * weight).exp2() - self.alternate_offset
    }
}

/// ISO 21496-1 gain map metadata. Headrooms are log2.
#[derive(Debug, Clone, PartialEq)]
pub struct GainMapMetadata {
    base_hdr_headroom: f64,
    alternate_hdr_headroom: f64,
    use_base_color_space: bool,
    channels: Vec<GainMapChannel>,
}

impl GainMapMetadata {
    /// `channels` holds one entry (one gain for all colour channels) or three (red, green, blue).
    ///
    /// # Errors
    ///
    /// Returns a [`ContractError`] when a headroom is not finite or the channel count is not 1 or 3.
    pub fn new(
        base_hdr_headroom: f64,
        alternate_hdr_headroom: f64,
        use_base_color_space: bool,
        channels: Vec<GainMapChannel>,
    ) -> Result<Self, ContractError> {
        finite("base HDR headroom", base_hdr_headroom)?;
        finite("alternate HDR headroom", alternate_hdr_headroom)?;
        if !matches!(channels.len(), 1 | 3) {
            return Err(ContractError::GainMapChannels(channels.len()));
        }
        Ok(Self {
            base_hdr_headroom,
            alternate_hdr_headroom,
            use_base_color_space,
            channels,
        })
    }

    #[must_use]
    pub const fn base_hdr_headroom(&self) -> f64 {
        self.base_hdr_headroom
    }

    #[must_use]
    pub const fn alternate_hdr_headroom(&self) -> f64 {
        self.alternate_hdr_headroom
    }

    #[must_use]
    pub const fn use_base_color_space(&self) -> bool {
        self.use_base_color_space
    }

    #[must_use]
    pub fn channels(&self) -> &[GainMapChannel] {
        &self.channels
    }

    /// ISO 21496-1 weight for a display whose log2 headroom is `display_headroom`, in [0, 1].
    ///
    /// It also covers an HDR base (alternate headroom below the base): the weight then grows as the display
    /// headroom falls towards the alternate's. Equal headrooms give 0.
    #[must_use]
    pub fn weight(&self, display_headroom: f64) -> f64 {
        let (base, alternate) = (self.base_hdr_headroom, self.alternate_hdr_headroom);
        if (alternate - base).abs() < f64::EPSILON || !display_headroom.is_finite() {
            return 0.0;
        }
        ((display_headroom - base) / (alternate - base)).clamp(0.0, 1.0)
    }

    /// Applies the map to one linear base pixel in the application primaries. `encoded` holds the gain map
    /// samples for that pixel; with a one-channel map, only `encoded[0]` is read.
    #[must_use]
    pub fn apply_pixel(&self, base: Rgb, encoded: Rgb, weight: f64) -> Rgb {
        let single = self.channels.len() == 1;
        std::array::from_fn(|channel| {
            let parameters = if single {
                &self.channels[0]
            } else {
                &self.channels[channel]
            };
            let sample = if single { encoded[0] } else { encoded[channel] };
            parameters.apply(base[channel], sample, weight)
        })
    }
}

/// Decoded gain map: encoded samples in [0, 1] (before the log2 gain mapping), plus metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct GainMap {
    width: u32,
    height: u32,
    channels: u8,
    samples: Vec<f16>,
    metadata: GainMapMetadata,
    application_primaries: Primaries,
}

impl GainMap {
    /// `channels` is 1 or 3. `application_primaries` are the primaries in which gain is applied: the base
    /// rendition's when the metadata says `use_base_color_space`, otherwise the alternate's.
    ///
    /// # Errors
    ///
    /// Returns a [`ContractError`] for a zero dimension, an unsupported channel count, a sample count that does
    /// not match the dimensions, or a sample outside [0, 1].
    pub fn new(
        width: u32,
        height: u32,
        channels: u8,
        samples: Vec<f16>,
        metadata: GainMapMetadata,
        application_primaries: Primaries,
    ) -> Result<Self, ContractError> {
        if !matches!(channels, 1 | 3) {
            return Err(ContractError::GainMapChannels(usize::from(channels)));
        }
        let expected = sample_count("gain map", width, height, usize::from(channels))?;
        if samples.len() != expected {
            return Err(ContractError::SampleCount {
                what: "gain map",
                expected,
                actual: samples.len(),
            });
        }
        if let Some((index, value)) = samples
            .iter()
            .map(|sample| sample.to_f32())
            .enumerate()
            .find(|(_, value)| !(0.0..=1.0).contains(value))
        {
            return Err(ContractError::GainSampleOutOfRange { index, value });
        }
        Ok(Self {
            width,
            height,
            channels,
            samples,
            metadata,
            application_primaries,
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
    pub const fn channels(&self) -> u8 {
        self.channels
    }

    #[must_use]
    pub fn samples(&self) -> &[f16] {
        &self.samples
    }

    #[must_use]
    pub const fn metadata(&self) -> &GainMapMetadata {
        &self.metadata
    }

    #[must_use]
    pub const fn application_primaries(&self) -> Primaries {
        self.application_primaries
    }
}
