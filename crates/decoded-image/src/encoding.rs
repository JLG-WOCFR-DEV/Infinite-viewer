use std::borrow::Cow;

use atlas_color_core::primaries::Primaries;
use atlas_color_core::transfer::SignalTransfer;
use serde::{Deserialize, Serialize};

use crate::error::ContractError;

/// Provenance of an embedded ICC profile. The profile bytes are never kept: only their length and BLAKE3 digest,
/// so cache keys and evidence can name a profile without carrying it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IccSummary {
    byte_len: usize,
    blake3: [u8; 32],
    matrix_shaper: bool,
}

impl IccSummary {
    /// Summarises `profile`. `matrix_shaper` tells whether the decoder converted it through its TRC and matrix
    /// (unclamped) rather than a LUT-based transform.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError::Empty`] for an empty profile.
    pub fn new(profile: &[u8], matrix_shaper: bool) -> Result<Self, ContractError> {
        if profile.is_empty() {
            return Err(ContractError::Empty { what: "ICC profile" });
        }
        Ok(Self {
            byte_len: profile.len(),
            blake3: *blake3::hash(profile).as_bytes(),
            matrix_shaper,
        })
    }

    #[must_use]
    pub const fn byte_len(&self) -> usize {
        self.byte_len
    }

    #[must_use]
    pub const fn blake3(&self) -> &[u8; 32] {
        &self.blake3
    }

    #[must_use]
    pub const fn matrix_shaper(&self) -> bool {
        self.matrix_shaper
    }
}

/// Why a decoder assumed a colour encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AssumedColor {
    /// Nothing was signalled; the format's default is sRGB.
    SrgbDefault,
    /// Nothing was signalled; `OpenEXR`'s default is linear Rec.709 primaries.
    LinearRec709Default,
    /// CICP code points were present but are not supported; sRGB was assumed.
    UnsupportedCicp,
    /// An ICC profile was present but could not be used; sRGB was assumed.
    UnusableIcc,
}

/// Red, green, blue and white xy chromaticities as the file stores them, such as an `OpenEXR` `chromaticities`
/// attribute. They are kept as f32 bit patterns so the signal stays `Eq` and `Hash`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Chromaticities {
    bits: [[u32; 2]; 4],
}

impl Chromaticities {
    /// Keeps `xy` (red, green, blue, white).
    ///
    /// # Errors
    ///
    /// Returns [`ContractError::NotFinite`] for a non-finite coordinate, and [`ContractError::NotPositive`] for a
    /// white whose y is not positive. A primary may sit at y = 0, as the Z axis of XYZ-encoded files does.
    pub fn new(xy: [[f32; 2]; 4]) -> Result<Self, ContractError> {
        for [x, y] in xy {
            finite("chromaticity x", f64::from(x))?;
            finite("chromaticity y", f64::from(y))?;
        }
        positive_finite("white chromaticity y", f64::from(xy[3][1]))?;
        // Adding 0.0 turns -0.0 into 0.0, so equal values have one bit pattern.
        Ok(Self {
            bits: xy.map(|pair| pair.map(|v| (v + 0.0).to_bits())),
        })
    }

    /// Red, green, blue and white xy.
    #[must_use]
    pub fn xy(&self) -> [[f32; 2]; 4] {
        self.bits.map(|pair| pair.map(f32::from_bits))
    }
}

/// How colour was signalled in the source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColorSignal {
    /// ITU-T H.273 code points: AVIF and HEIF `nclx`, PNG `cICP`, JPEG XL enumerated colour encoding.
    Cicp {
        primaries: u8,
        transfer: u8,
        matrix: u8,
        full_range: bool,
    },
    /// An embedded ICC profile.
    Icc(IccSummary),
    /// The file names sRGB without carrying a profile: a PNG `sRGB` chunk, EXIF colour space 1.
    NamedSrgb,
    /// Primaries given as chromaticities, for linear samples: an `OpenEXR` `chromaticities` attribute.
    Chromaticities(Chromaticities),
    /// Nothing usable was signalled; the decoder applied a default.
    Assumed(AssumedColor),
}

impl ColorSignal {
    /// Primaries named by CICP code points, when supported.
    #[must_use]
    pub const fn cicp_primaries(&self) -> Option<Primaries> {
        match self {
            Self::Cicp { primaries, .. } => Primaries::from_cicp(*primaries),
            Self::Icc(_) | Self::NamedSrgb | Self::Chromaticities(_) | Self::Assumed(_) => None,
        }
    }

    /// Transfer named by CICP code points, when supported.
    #[must_use]
    pub const fn cicp_transfer(&self) -> Option<SignalTransfer> {
        match self {
            Self::Cicp { transfer, .. } => SignalTransfer::from_cicp(*transfer),
            Self::Icc(_) | Self::NamedSrgb | Self::Chromaticities(_) | Self::Assumed(_) => None,
        }
    }
}

/// What the source file declared, kept apart from the working-space pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceEncoding {
    codec: Cow<'static, str>,
    bits_per_sample: u8,
    float_samples: bool,
    signal: ColorSignal,
    content_peak_nits: Option<f32>,
}

impl SourceEncoding {
    /// Describes a source.
    ///
    /// `codec` is a stable identifier such as `"avif"` or `"png"`. Integer samples have 1 to 32 bits, as TIFF
    /// allows (24-bit scans exist); float samples have 16 or 32 bits. `content_peak_nits` is the `MaxCLL` or mastering display peak, when present.
    ///
    /// # Errors
    ///
    /// Returns a [`ContractError`] for an empty codec name, an unsupported bit depth, or a content peak that is
    /// not finite and positive.
    pub fn new(
        codec: impl Into<Cow<'static, str>>,
        bits_per_sample: u8,
        float_samples: bool,
        signal: ColorSignal,
        content_peak_nits: Option<f32>,
    ) -> Result<Self, ContractError> {
        let codec = codec.into();
        if codec.is_empty() {
            return Err(ContractError::Empty { what: "codec name" });
        }
        let supported = if float_samples {
            matches!(bits_per_sample, 16 | 32)
        } else {
            (1..=32).contains(&bits_per_sample)
        };
        if !supported {
            return Err(ContractError::BitDepth {
                bits: bits_per_sample,
                kind: if float_samples { "float" } else { "integer" },
            });
        }
        if let Some(peak) = content_peak_nits {
            positive_finite("content peak", f64::from(peak))?;
        }
        Ok(Self {
            codec,
            bits_per_sample,
            float_samples,
            signal,
            content_peak_nits,
        })
    }

    #[must_use]
    pub fn codec(&self) -> &str {
        &self.codec
    }

    #[must_use]
    pub const fn bits_per_sample(&self) -> u8 {
        self.bits_per_sample
    }

    #[must_use]
    pub const fn float_samples(&self) -> bool {
        self.float_samples
    }

    #[must_use]
    pub const fn signal(&self) -> &ColorSignal {
        &self.signal
    }

    #[must_use]
    pub const fn content_peak_nits(&self) -> Option<f32> {
        self.content_peak_nits
    }

    /// Whether the source holds more than 8 bits per sample, or float samples.
    #[must_use]
    pub const fn is_deep(&self) -> bool {
        self.float_samples || self.bits_per_sample > 8
    }
}

pub fn positive_finite(field: &'static str, value: f64) -> Result<f64, ContractError> {
    if !value.is_finite() {
        return Err(ContractError::NotFinite { field, value });
    }
    if value <= 0.0 {
        return Err(ContractError::NotPositive { field, value });
    }
    Ok(value)
}

pub const fn finite(field: &'static str, value: f64) -> Result<f64, ContractError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ContractError::NotFinite { field, value })
    }
}
