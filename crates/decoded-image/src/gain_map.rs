#![allow(
    clippy::suboptimal_flops,
    reason = "the gain formula keeps the ISO 21496-1 order so it can be checked against the standard"
)]

use atlas_color_core::matrix::{Rgb, mul_vec};
use atlas_color_core::primaries::{Primaries, conversion};
use half::f16;

use crate::encoding::{finite, positive_finite};
use crate::error::ContractError;
use crate::image::sample_count;
use crate::samples::SampleBuffer;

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

    /// ISO 21496-1 weight for a display whose log2 headroom is `display_headroom`, in [-1, 1].
    ///
    /// Stored gains always run from the lesser to the greater headroom, so an HDR base (alternate headroom below
    /// the base's) takes them with a negative weight, which grows in magnitude as the display headroom falls
    /// towards the alternate's. Equal headrooms give 0.
    #[must_use]
    pub fn weight(&self, display_headroom: f64) -> f64 {
        let (base, alternate) = (self.base_hdr_headroom, self.alternate_hdr_headroom);
        if (alternate - base).abs() < f64::EPSILON || !display_headroom.is_finite() {
            return 0.0;
        }
        let weight = ((display_headroom - base) / (alternate - base)).clamp(0.0, 1.0);
        if alternate < base { -weight } else { weight }
    }

    /// Applies the map to one linear base pixel in the application primaries. `encoded` holds the gain map
    /// samples for that pixel; with one-channel metadata, only `encoded[0]` is read.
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

/// Largest finite f16: gained values beyond it are clamped rather than turned into infinities.
const F16_MAX: f64 = 65_504.0;

/// Decoded gain map: encoded samples in [0, 1] (before the log2 gain mapping), plus metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct GainMap {
    width: u32,
    height: u32,
    channels: u8,
    samples: SampleBuffer,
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
        samples: impl Into<SampleBuffer>,
        metadata: GainMapMetadata,
        application_primaries: Primaries,
    ) -> Result<Self, ContractError> {
        let samples = samples.into();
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

    /// The encoded sample at `(u, v)` in map pixels, pixel centres on half integers, interpolated bilinearly. A
    /// one-channel map gives the same value on every channel.
    fn sample(&self, u: f64, v: f64) -> Rgb {
        let channels = usize::from(self.channels);
        let (width, height) = (self.width as usize, self.height as usize);
        let axis = |position: f64, size: usize| {
            let centred = (position - 0.5).max(0.0);
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a non-negative pixel coordinate, far below 2^52"
            )]
            let first = (centred.floor() as usize).min(size - 1);
            (
                first,
                (first + 1).min(size - 1),
                (centred - centred.floor()).min(1.0),
            )
        };
        let (x0, x1, fx) = axis(u, width);
        let (y0, y1, fy) = axis(v, height);
        let at = |x: usize, y: usize, channel: usize| {
            f64::from(self.samples[(y * width + x) * channels + channel].to_f32())
        };
        let value = |channel: usize| {
            let top = at(x0, y0, channel) * (1.0 - fx) + at(x1, y0, channel) * fx;
            let bottom = at(x0, y1, channel) * (1.0 - fx) + at(x1, y1, channel) * fx;
            top * (1.0 - fy) + bottom * fy
        };
        if channels == 1 {
            [value(0); 3]
        } else {
            [value(0), value(1), value(2)]
        }
    }

    /// CPU reference of the output pass: the base's working-space RGBA with the map applied for a display of
    /// `display_headroom` (log2). The base goes to the application primaries, takes its gain per ISO 21496-1 and
    /// comes back; alpha is untouched. The map is resampled to the base's size.
    ///
    /// `pixels` must hold `width × height` RGBA pixels.
    #[must_use]
    pub fn apply(&self, pixels: &[f16], width: u32, height: u32, display_headroom: f64) -> Vec<f16> {
        let weight = self.metadata.weight(display_headroom);
        let to_application = conversion(Primaries::Rec2020, self.application_primaries);
        let to_working = conversion(self.application_primaries, Primaries::Rec2020);
        let (x_scale, y_scale) = (
            f64::from(self.width) / f64::from(width),
            f64::from(self.height) / f64::from(height),
        );
        let row_width = width as usize;
        let mut out = pixels.to_vec();
        for (row, line) in out.chunks_exact_mut(row_width * 4).enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "row indices are far below 2^52")]
            let v = (row as f64 + 0.5) * y_scale;
            for (column, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "column indices are far below 2^52")]
                let u = (column as f64 + 0.5) * x_scale;
                let base = [pixel[0], pixel[1], pixel[2]].map(|value| f64::from(value.to_f32()));
                let gained =
                    self.metadata
                        .apply_pixel(mul_vec(&to_application, base), self.sample(u, v), weight);
                for (channel, value) in pixel.iter_mut().zip(mul_vec(&to_working, gained)) {
                    *channel = f16::from_f64(value.clamp(-F16_MAX, F16_MAX));
                }
            }
        }
        out
    }
}
