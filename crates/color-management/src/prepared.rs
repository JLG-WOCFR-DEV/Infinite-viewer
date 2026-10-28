//! A conversion prepared for one sample type, so that whole rows convert fast.
//!
//! [`WorkingConversion::to_working`] evaluates the tone curves in f64 for every pixel: exact, but around a second per
//! 24 MP image. A prepared conversion keeps the result within f32 rounding of that reference:
//!
//! - separable conversions (every transfer but HLG, and matrix-shaper profiles) look integer codes up in a table per
//!   channel (256 or 65 536 entries, computed with the f64 reference), then apply the matrix in f32. Float samples
//!   evaluate the curve per sample, still in f64, and skip it entirely when it is linear;
//! - HLG, whose OOTF depends on each pixel's luminance, keeps the f64 reference per pixel;
//! - lookup-table ICC profiles convert each row in one `moxcms` call.

use atlas_color_core::tone_curve::ToneCurve;
use atlas_color_core::transfer::SignalTransfer;
use atlas_color_core::working::{MatrixShaper, SignalColor};
use half::f16;

use crate::{ConversionError, LutConversion, WorkingConversion};

/// The type of the samples a prepared conversion receives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    U8,
    U16,
    Float,
}

/// One row of interleaved samples (1 to 4 channels) in its own type. F16 is given as bit patterns.
#[derive(Debug, Clone, Copy)]
pub enum Row<'a> {
    U8(&'a [u8]),
    U16(&'a [u16]),
    F16(&'a [u16]),
    F32(&'a [f32]),
}

impl Row<'_> {
    const fn len(&self) -> usize {
        match self {
            Self::U8(samples) => samples.len(),
            Self::U16(samples) | Self::F16(samples) => samples.len(),
            Self::F32(samples) => samples.len(),
        }
    }

    /// Code of sample `index`, for the integer kinds.
    fn code(&self, index: usize) -> usize {
        match self {
            Self::U8(samples) => usize::from(samples[index]),
            Self::U16(samples) => usize::from(samples[index]),
            Self::F16(_) | Self::F32(_) => 0,
        }
    }

    /// Normalised value of sample `index`: integers divided by their maximum, floats unchanged.
    fn value(&self, index: usize) -> f32 {
        match self {
            Self::U8(samples) => f32::from(samples[index]) / f32::from(u8::MAX),
            Self::U16(samples) => f32::from(samples[index]) / f32::from(u16::MAX),
            Self::F16(samples) => f16::from_bits(samples[index]).to_f32(),
            Self::F32(samples) => samples[index],
        }
    }

    const fn is_integer(&self) -> bool {
        matches!(self, Self::U8(_) | Self::U16(_))
    }
}

/// How one channel's signal becomes linear light.
#[derive(Debug, Clone)]
enum Linearise<'a> {
    Identity,
    /// Indexed by code, for integer samples.
    Table(Vec<f32>),
    Signal(SignalColor),
    Curve(&'a ToneCurve),
}

impl Linearise<'_> {
    fn eval(&self, value: f32, code: usize) -> f32 {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "the f64 reference is rounded to the f32 the working image is computed in"
        )]
        match self {
            Self::Identity => value,
            Self::Table(table) => table[code],
            Self::Signal(colour) => colour
                .channel_to_linear(f64::from(value))
                .map_or(value, |linear| linear as f32),
            Self::Curve(curve) => curve.eval(f64::from(value)) as f32,
        }
    }
}

#[derive(Debug, Clone)]
struct Separable<'a> {
    channels: [Linearise<'a>; 3],
    matrix: [[f32; 3]; 3],
}

#[derive(Debug, Clone)]
enum Kind<'a> {
    Separable(Box<Separable<'a>>),
    PerPixel(&'a WorkingConversion),
    Lut(&'a LutConversion),
}

/// A [`WorkingConversion`] prepared for one [`SampleKind`]. Shareable across threads.
#[derive(Debug, Clone)]
pub struct Prepared<'a> {
    kind: Kind<'a>,
    samples: SampleKind,
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the matrix is applied in f32, the precision of the working image before f16"
)]
fn matrix_f32(matrix: &[[f64; 3]; 3]) -> [[f32; 3]; 3] {
    matrix.map(|row| row.map(|v| v as f32))
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "table entries are the f64 reference rounded to f32"
)]
fn table(kind: SampleKind, linear: impl Fn(f64) -> f64) -> Option<Vec<f32>> {
    let max = match kind {
        SampleKind::U8 => u32::from(u8::MAX),
        SampleKind::U16 => u32::from(u16::MAX),
        SampleKind::Float => return None,
    };
    Some(
        (0..=max)
            .map(|code| linear(f64::from(code) / f64::from(max)) as f32)
            .collect(),
    )
}

impl WorkingConversion {
    /// Prepares this conversion for samples of `kind`. Building the tables of a 16-bit source evaluates 65 536 codes
    /// per curve, a few milliseconds; a separable [`SignalColor`] shares one table for its three channels.
    #[must_use]
    pub fn prepare(&self, kind: SampleKind) -> Prepared<'_> {
        let kind_of = kind;
        let kind = match self {
            Self::Signal(colour) if colour.transfer() == SignalTransfer::Hlg => Kind::PerPixel(self),
            Self::Signal(colour) => {
                let linearise = if colour.transfer() == SignalTransfer::Linear {
                    Linearise::Identity
                } else {
                    table(kind, |v| colour.channel_to_linear(v).unwrap_or(v))
                        .map_or(Linearise::Signal(*colour), Linearise::Table)
                };
                Kind::Separable(Box::new(Separable {
                    channels: [linearise.clone(), linearise.clone(), linearise],
                    matrix: matrix_f32(colour.matrix()),
                }))
            }
            Self::MatrixShaper(profile) => shaper(profile, kind).unwrap_or(Kind::PerPixel(self)),
            Self::Lut(lut) => Kind::Lut(lut),
        };
        Prepared {
            kind,
            samples: kind_of,
        }
    }
}

fn shaper(profile: &MatrixShaper, kind: SampleKind) -> Option<Kind<'_>> {
    let channel = |index: usize| -> Option<Linearise<'_>> {
        let curve = profile.curve(index)?;
        Some(match curve {
            ToneCurve::Identity => Linearise::Identity,
            _ => table(kind, |v| curve.eval(v)).map_or(Linearise::Curve(curve), Linearise::Table),
        })
    };
    Some(Kind::Separable(Box::new(Separable {
        channels: [channel(0)?, channel(1)?, channel(2)?],
        matrix: matrix_f32(profile.matrix()),
    })))
}

impl Prepared<'_> {
    /// Converts one row of `channels`-channel samples (gray replicated, alpha ignored) into working-space RGB.
    ///
    /// # Errors
    ///
    /// Returns [`ConversionError::Layout`] when `row` and `out` disagree on the pixel count or `channels` is not 1 to
    /// 4, [`ConversionError::SampleKind`] when `row` is not of the kind this conversion was prepared for, and
    /// [`ConversionError::Lut`] when `moxcms` fails.
    pub fn convert_row(&self, row: Row<'_>, channels: usize, out: &mut [f32]) -> Result<(), ConversionError> {
        let matches_kind = matches!(
            (self.samples, row),
            (SampleKind::U8, Row::U8(_))
                | (SampleKind::U16, Row::U16(_))
                | (SampleKind::Float, Row::F16(_) | Row::F32(_))
        );
        if !matches_kind {
            return Err(ConversionError::SampleKind);
        }
        if !(1..=4).contains(&channels)
            || !row.len().is_multiple_of(channels)
            || row.len() / channels * 3 != out.len()
        {
            return Err(ConversionError::Layout(row.len()));
        }
        let colour_index =
            |pixel: usize, channel: usize| pixel * channels + if channels < 3 { 0 } else { channel };
        match &self.kind {
            Kind::Separable(separable) => {
                let Separable {
                    channels: curves,
                    matrix,
                } = separable.as_ref();
                let integer = row.is_integer();
                for (pixel, rgb) in out.chunks_exact_mut(3).enumerate() {
                    let linear: [f32; 3] = std::array::from_fn(|c| {
                        let index = colour_index(pixel, c);
                        let code = if integer { row.code(index) } else { 0 };
                        curves[c].eval(row.value(index), code)
                    });
                    for (value, weights) in rgb.iter_mut().zip(matrix) {
                        *value = weights[2]
                            .mul_add(linear[2], weights[1].mul_add(linear[1], weights[0] * linear[0]));
                    }
                }
                Ok(())
            }
            Kind::PerPixel(conversion) => {
                for (pixel, rgb) in out.chunks_exact_mut(3).enumerate() {
                    let signal = std::array::from_fn(|c| f64::from(row.value(colour_index(pixel, c))));
                    let working = conversion.to_working(signal)?;
                    #[allow(
                        clippy::cast_possible_truncation,
                        reason = "the working image is computed in f32"
                    )]
                    rgb.copy_from_slice(&working.map(|v| v as f32));
                }
                Ok(())
            }
            Kind::Lut(lut) => {
                for (pixel, rgb) in out.chunks_exact_mut(3).enumerate() {
                    for (c, value) in rgb.iter_mut().enumerate() {
                        *value = row.value(colour_index(pixel, c));
                    }
                }
                lut.convert(out)
            }
        }
    }
}
