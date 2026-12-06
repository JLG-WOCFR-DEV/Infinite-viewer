//! v2 colour management (phase 2, P2.1): from what a file declares to the working space of ADR 0035, linear
//! Rec.2020 (D65) with 1.0 = 203 cd/m².
//!
//! A decoder reads its container's colour declaration into a [`Declaration`] and calls [`resolve`]. The result
//! holds the [`ColorSignal`] for its `SourceEncoding` and a [`WorkingConversion`] for its samples:
//!
//! - CICP code points, a named sRGB, `OpenEXR` chromaticities and format defaults convert analytically through
//!   `color-core`, in f64 and unclamped;
//! - ICC matrix-shaper and gray profiles convert through their own tone curves and colorants, also unclamped: a
//!   colour outside Rec.2020 keeps negative components instead of being clipped. A profile's `cicp` tag, when it
//!   names supported code points, takes precedence over its curves, as ICC.1:2022 intends for HDR profiles;
//! - ICC profiles built on lookup tables (`A2B0`, `A2B1`) go through `moxcms` in f32 into linear Rec.2020. Their
//!   input is clamped to [0, 1] and their output is not.
//!
//! [`resolve`] never fails: an unusable declaration falls back to sRGB, and the signal records why
//! ([`AssumedColor`]).

mod icc;
mod interpolated;
mod prepared;

use std::sync::Arc;

use atlas_color_core::matrix::Rgb;
use atlas_color_core::primaries::{Primaries, conversion};
use atlas_color_core::transfer::SignalTransfer;
use atlas_color_core::working::{MatrixShaper, SignalColor, from_chromaticities_absolute};
use decoded_image::{AssumedColor, Chromaticities, ColorSignal, IccSummary};
use thiserror::Error;

pub use interpolated::InterpolatedCurve;
pub use prepared::{Prepared, Row, SampleKind};

/// ITU-T H.273 code point for "unspecified", in both the primaries and the transfer tables.
const CICP_UNSPECIFIED: u8 = 2;

/// How far a profile's colorants may sit from a standard's: colorants round to s15Fixed16 and profiles round further.
const PRIMARIES_TOLERANCE: f64 = 0.01;

/// What a file declares about its colour, as its decoder reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Declaration<'a> {
    /// ITU-T H.273 code points: AVIF and HEIF `nclx`, PNG `cICP`, JPEG XL enumerated colour encoding. The samples
    /// handed to the conversion are full-range RGB: a decoder applies the matrix and the range first.
    Cicp {
        primaries: u8,
        transfer: u8,
        matrix: u8,
        full_range: bool,
    },
    /// The bytes of an embedded ICC profile.
    Icc(&'a [u8]),
    /// sRGB named without a profile: PNG `sRGB` chunk, EXIF colour space 1.
    NamedSrgb,
    /// Red, green, blue and white xy chromaticities of linear samples: an `OpenEXR` `chromaticities` attribute.
    Chromaticities([[f32; 2]; 4]),
    /// Nothing declared: the format's default applies.
    Absent(FormatDefault),
}

/// The colour a format implies when its file declares none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatDefault {
    /// sRGB, the default of PNG, JPEG, TIFF, WebP and most other formats.
    Srgb,
    /// Linear light in Rec.709 primaries, the `OpenEXR` default.
    LinearRec709,
}

/// A declaration resolved: how to convert the samples, and what to record about the source.
#[derive(Debug, Clone)]
pub struct Resolved {
    conversion: WorkingConversion,
    signal: ColorSignal,
}

impl Resolved {
    #[must_use]
    pub const fn conversion(&self) -> &WorkingConversion {
        &self.conversion
    }

    /// The signal for the source's `SourceEncoding`.
    #[must_use]
    pub const fn signal(&self) -> ColorSignal {
        self.signal
    }

    /// The standard primaries of the samples, for a gain map that applies in them. `None` for any other gamut.
    #[must_use]
    pub fn primaries(&self) -> Option<Primaries> {
        match self.signal {
            ColorSignal::Cicp {
                primaries: CICP_UNSPECIFIED,
                ..
            }
            | ColorSignal::NamedSrgb
            | ColorSignal::Assumed(_) => Some(Primaries::Srgb),
            ColorSignal::Cicp { .. } => self.signal.cicp_primaries(),
            ColorSignal::Icc(_) | ColorSignal::Chromaticities(_) => self.measured_primaries(),
        }
    }

    /// Matches where the three unit signals land, relative to white. Unit signals stay put through any transfer
    /// that maps 0 to 0 and 1 to 1, so the curve does not matter.
    fn measured_primaries(&self) -> Option<Primaries> {
        let white = self.conversion.to_working([1.0; 3]).ok()?[1];
        if !white.is_finite() || white <= 0.0 {
            return None;
        }
        let units: [Rgb; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let columns = units
            .iter()
            .map(|unit| self.conversion.to_working(*unit).ok())
            .collect::<Option<Vec<_>>>()?;
        [Primaries::Srgb, Primaries::DisplayP3, Primaries::Rec2020]
            .into_iter()
            .find(|candidate| {
                let expected = conversion(*candidate, Primaries::Rec2020);
                columns.iter().enumerate().all(|(column, values)| {
                    values
                        .iter()
                        .zip(&expected)
                        .all(|(value, row)| (value / white - row[column]).abs() < PRIMARIES_TOLERANCE)
                })
            })
    }
}

/// How one source's samples reach the working space.
#[derive(Debug, Clone)]
pub enum WorkingConversion {
    /// Known primaries and transfer, analytic.
    Signal(SignalColor),
    /// An ICC matrix-shaper or gray profile, analytic.
    MatrixShaper(MatrixShaper),
    /// An ICC profile built on lookup tables, through `moxcms`.
    Lut(LutConversion),
}

impl WorkingConversion {
    /// One pixel's signal → working space. The analytic conversions run in f64; the lookup table path in f32.
    ///
    /// # Errors
    ///
    /// Returns [`ConversionError::Lut`] when `moxcms` fails on the pixel.
    pub fn to_working(&self, signal: Rgb) -> Result<Rgb, ConversionError> {
        match self {
            Self::Signal(colour) => Ok(colour.to_working(signal)),
            Self::MatrixShaper(profile) => Ok(profile.to_working(signal)),
            Self::Lut(lut) => {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "the lookup table path runs in f32, the precision moxcms computes in"
                )]
                let mut pixel = signal.map(|v| v as f32);
                lut.convert(&mut pixel)?;
                Ok(pixel.map(f64::from))
            }
        }
    }

    /// Converts interleaved RGB signals to working-space values in place.
    ///
    /// # Errors
    ///
    /// Returns [`ConversionError::Layout`] when `pixels` is not a whole number of RGB triples, and
    /// [`ConversionError::Lut`] when `moxcms` fails.
    pub fn convert(&self, pixels: &mut [f32]) -> Result<(), ConversionError> {
        if !pixels.len().is_multiple_of(3) {
            return Err(ConversionError::Layout(pixels.len()));
        }
        if let Self::Lut(lut) = self {
            return lut.convert(pixels);
        }
        for pixel in pixels.as_chunks_mut::<3>().0 {
            let working = self.to_working([pixel[0], pixel[1], pixel[2]].map(f64::from))?;
            for (sample, value) in pixel.iter_mut().zip(working) {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "the slice API stores f32; callers needing f64 use `to_working`"
                )]
                let value = value as f32;
                *sample = value;
            }
        }
        Ok(())
    }
}

/// A `moxcms` transform from a lookup-table ICC profile into linear Rec.2020.
#[derive(Clone)]
pub struct LutConversion {
    executor: Arc<moxcms::TransformF32Executor>,
}

impl LutConversion {
    fn convert(&self, pixels: &mut [f32]) -> Result<(), ConversionError> {
        for sample in pixels.iter_mut() {
            *sample = sample.clamp(0.0, 1.0);
        }
        let source = pixels.to_vec();
        self.executor
            .transform(&source, pixels)
            .map_err(|error| ConversionError::Lut(error.to_string()))
    }
}

impl std::fmt::Debug for LutConversion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LutConversion")
    }
}

/// A conversion that could not run.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ConversionError {
    #[error("{0} samples are not a whole number of RGB pixels")]
    Layout(usize),
    #[error("ICC lookup table transform failed: {0}")]
    Lut(String),
    #[error("the row's sample type is not the one the conversion was prepared for")]
    SampleKind,
}

/// Resolves a declaration. Unusable declarations fall back to sRGB; the returned signal says so.
#[must_use]
pub fn resolve(declaration: Declaration<'_>) -> Resolved {
    match declaration {
        Declaration::Cicp {
            primaries,
            transfer,
            matrix,
            full_range,
        } => {
            let signal = ColorSignal::Cicp {
                primaries,
                transfer,
                matrix,
                full_range,
            };
            cicp_colour(primaries, transfer).map_or_else(
                || srgb(AssumedColor::UnsupportedCicp),
                |colour| Resolved {
                    conversion: WorkingConversion::Signal(colour),
                    signal,
                },
            )
        }
        Declaration::Icc(profile) => icc::conversion(profile)
            .ok()
            .and_then(|(conversion, analytic)| {
                let summary = IccSummary::new(profile, analytic).ok()?;
                Some(Resolved {
                    conversion,
                    signal: ColorSignal::Icc(summary),
                })
            })
            .unwrap_or_else(|| srgb(AssumedColor::UnusableIcc)),
        Declaration::NamedSrgb => Resolved {
            conversion: WorkingConversion::Signal(SignalColor::new(Primaries::Srgb, SignalTransfer::Srgb)),
            signal: ColorSignal::NamedSrgb,
        },
        Declaration::Chromaticities(xy) => {
            let chromaticities = Chromaticities::new(xy).ok();
            let matrix = from_chromaticities_absolute(xy.map(|pair| pair.map(f64::from)));
            match (chromaticities, matrix) {
                (Some(chromaticities), Some(matrix)) => Resolved {
                    conversion: WorkingConversion::Signal(SignalColor::with_matrix(
                        matrix,
                        SignalTransfer::Linear,
                    )),
                    signal: ColorSignal::Chromaticities(chromaticities),
                },
                _ => linear_rec709(),
            }
        }
        Declaration::Absent(FormatDefault::Srgb) => srgb(AssumedColor::SrgbDefault),
        Declaration::Absent(FormatDefault::LinearRec709) => linear_rec709(),
    }
}

/// Samples a platform decoder already converted into the working space.
///
/// For `ColorSync` drawing into extended linear Rec.2020: the conversion is the identity, and `signal` records what
/// the file declared.
#[must_use]
pub fn already_in_working_space(signal: ColorSignal) -> Resolved {
    Resolved {
        conversion: WorkingConversion::Signal(SignalColor::new(Primaries::Rec2020, SignalTransfer::Linear)),
        signal,
    }
}

/// Supported code points, with "unspecified" read as sRGB for that component alone.
fn cicp_colour(primaries: u8, transfer: u8) -> Option<SignalColor> {
    let primaries = if primaries == CICP_UNSPECIFIED {
        Primaries::Srgb
    } else {
        Primaries::from_cicp(primaries)?
    };
    let transfer = if transfer == CICP_UNSPECIFIED {
        SignalTransfer::Srgb
    } else {
        SignalTransfer::from_cicp(transfer)?
    };
    Some(SignalColor::new(primaries, transfer))
}

fn srgb(reason: AssumedColor) -> Resolved {
    Resolved {
        conversion: WorkingConversion::Signal(SignalColor::new(Primaries::Srgb, SignalTransfer::Srgb)),
        signal: ColorSignal::Assumed(reason),
    }
}

fn linear_rec709() -> Resolved {
    Resolved {
        conversion: WorkingConversion::Signal(SignalColor::new(Primaries::Srgb, SignalTransfer::Linear)),
        signal: ColorSignal::Assumed(AssumedColor::LinearRec709Default),
    }
}
