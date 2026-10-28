//! The versioned synthetic fixtures (phase 2 plan, P2.0 item 1).
//!
//! Each fixture is built in memory, byte for byte the same on every run, from the chart in [`crate::chart`].
//! Its expected values are computed from the samples the file actually stores, so quantisation is part of the
//! expectation and never counted as decoder error.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::io::Cursor;

use atlas_color_core::matrix::{Rgb, mul_vec};
use atlas_color_core::primaries::Primaries;
use exr::prelude::{Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2, WritableImage};
use half::f16;
use moxcms::{ColorProfile, ToneReprCurve};
use serde::Serialize;
use tiff::encoder::{TiffEncoder, colortype};
use tiff::tags::Tag;

use crate::FixtureError;
use crate::chart::{self, GRADIENT_ROWS, Gradient, HEIGHT, PATCH, Range, WIDTH};
use crate::colour::{SampleType, SourcePrimaries, Transfer};

/// Version of the generator, recorded in every report. Bump it whenever a fixture's bytes or values change.
pub const GENERATOR_VERSION: &str = "3";

/// Container a fixture is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Container {
    Png,
    Tiff,
    Exr,
}

impl Container {
    /// File extension, without the dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Tiff => "tif",
            Self::Exr => "exr",
        }
    }
}

/// How a fixture declares its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Declaration {
    /// PNG `sRGB` chunk.
    SrgbChunk,
    /// Embedded matrix-shaper ICC profile (PNG `iCCP`, TIFF tag 34675).
    Icc { profile: IccProfile },
    /// PNG `cICP` chunk (ITU-T H.273 code points, full range, matrix 0).
    Cicp { primaries: u8, transfer: u8 },
    /// `OpenEXR` `chromaticities` attribute.
    ExrChromaticities { primaries: SourcePrimaries },
}

/// The ICC profiles the fixtures embed, all built by `moxcms` from its published constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IccProfile {
    /// Display P3 with the sRGB tone curve; the profile's `cicp` tag is removed, so a decoder must use the matrix
    /// and curves.
    DisplayP3,
    /// `ProPhoto` RGB (D50) with a gamma 1.8 curve.
    ProPhoto,
    /// sRGB primaries with a linear (gamma 1.0) curve, for floating-point samples.
    LinearSrgb,
}

/// The ICC header's creation date and time.
pub const ICC_DATE_TIME: std::ops::Range<usize> = 24..36;
/// 27 October 2026, 00:00:00, as six big-endian u16: the date the fixtures were first generated.
pub const ICC_FIXED_DATE_TIME: [u8; 12] = [0x07, 0xea, 0, 10, 0, 27, 0, 0, 0, 0, 0, 0];

impl IccProfile {
    fn profile(self) -> ColorProfile {
        match self {
            Self::DisplayP3 => {
                let mut profile = ColorProfile::new_display_p3();
                profile.cicp = None;
                profile
            }
            Self::ProPhoto => ColorProfile::new_pro_photo_rgb(),
            Self::LinearSrgb => {
                let mut profile = ColorProfile::new_srgb();
                let linear = ToneReprCurve::Lut(vec![256]);
                profile.red_trc = Some(linear.clone());
                profile.green_trc = Some(linear.clone());
                profile.blue_trc = Some(linear);
                profile.cicp = None;
                profile
            }
        }
    }

    /// The encoded profile.
    ///
    /// # Errors
    ///
    /// Returns [`FixtureError::Icc`] when `moxcms` cannot encode the profile.
    pub fn bytes(self) -> Result<Vec<u8>, FixtureError> {
        let mut bytes = self
            .profile()
            .encode()
            .map_err(|error| FixtureError::Icc(error.to_string()))?;
        // `moxcms` stamps the encoding time into the header (ICC.1 7.2.8), so two builds straddling a second
        // differed. The profile ID stays zero, so nothing else depends on these bytes.
        bytes
            .get_mut(ICC_DATE_TIME)
            .ok_or_else(|| FixtureError::Icc("profile shorter than its header".to_owned()))?
            .copy_from_slice(&ICC_FIXED_DATE_TIME);
        // ICC.1 7.2.2 pads a profile to a multiple of four bytes, and libpng refuses one that is not; `moxcms`
        // does not pad. The header's size field follows.
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        let size = u32::try_from(bytes.len())
            .map_err(|_| FixtureError::Icc("profile larger than 4 GiB".to_owned()))?
            .to_be_bytes();
        bytes
            .get_mut(..4)
            .ok_or_else(|| FixtureError::Icc("profile shorter than its header".to_owned()))?
            .copy_from_slice(&size);
        Ok(bytes)
    }

    /// The transfer function the profile's curves describe, as stored (a `curv` gamma is u8.8 fixed point).
    fn transfer(self) -> Result<Transfer, FixtureError> {
        match self {
            Self::DisplayP3 => Ok(Transfer::Srgb),
            Self::LinearSrgb => Ok(Transfer::Linear),
            Self::ProPhoto => match self.profile().red_trc {
                Some(ToneReprCurve::Lut(entries)) if entries.len() == 1 => {
                    Ok(Transfer::Gamma(f64::from(entries[0]) / 256.0))
                }
                _ => Err(FixtureError::Icc(
                    "ProPhoto curve is not a single gamma".to_owned(),
                )),
            },
        }
    }
}

/// One patch and the working-space value a correct decoder produces for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpectedPatch {
    pub index: u32,
    pub x: u32,
    pub y: u32,
    /// Relative linear light in the fixture's primaries, before quantisation.
    pub source_linear: Rgb,
    /// Linear Rec.2020 (D65), 1.0 = 203 cd/m², after quantisation.
    pub working: Rgb,
    /// True when the patch is brighter than reference white (measured in luminance, not ΔE2000).
    pub hdr: bool,
}

/// A synthetic fixture and what decoding it must give.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fixture {
    pub id: &'static str,
    pub description: &'static str,
    pub container: Container,
    pub sample_type: SampleType,
    pub primaries: SourcePrimaries,
    pub transfer: Transfer,
    pub declaration: Declaration,
    pub width: u32,
    pub height: u32,
    pub patches: Vec<ExpectedPatch>,
    /// Distinct grey levels the file stores along the gradient strip.
    pub gradient_levels: usize,
    /// Distinct green values of the strip's working-space values once rounded to f16, the working format. A
    /// decoder writing f16 keeps at most this many; one writing wider floats keeps [`Self::gradient_levels`].
    pub gradient_levels_f16: usize,
    #[serde(skip)]
    pub bytes: Vec<u8>,
    #[serde(skip)]
    pub(crate) signals: Vec<Rgb>,
}

impl Fixture {
    /// File name: the identifier and the container's extension.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.id, self.container.extension())
    }

    /// The signals the file stores, row-major RGB, as f64.
    #[must_use]
    pub fn stored_signals(&self) -> &[Rgb] {
        &self.signals
    }
}

struct Spec {
    id: &'static str,
    description: &'static str,
    container: Container,
    sample_type: SampleType,
    primaries: SourcePrimaries,
    declaration: Declaration,
    range: Range,
}

const SPECS: [Spec; 8] = [
    Spec {
        id: "png8-srgb",
        description: "Control: 8-bit PNG, sRGB chunk. The current 8-bit path should already pass it.",
        container: Container::Png,
        sample_type: SampleType::U8,
        primaries: SourcePrimaries::Srgb,
        declaration: Declaration::SrgbChunk,
        range: Range::Sdr,
    },
    Spec {
        id: "png16-srgb",
        description: "16-bit PNG, sRGB chunk.",
        container: Container::Png,
        sample_type: SampleType::U16,
        primaries: SourcePrimaries::Srgb,
        declaration: Declaration::SrgbChunk,
        range: Range::Sdr,
    },
    Spec {
        id: "png16-display-p3-icc",
        description: "16-bit PNG, Display P3 ICC profile (matrix and curves, no cicp tag).",
        container: Container::Png,
        sample_type: SampleType::U16,
        primaries: SourcePrimaries::DisplayP3,
        declaration: Declaration::Icc {
            profile: IccProfile::DisplayP3,
        },
        range: Range::Sdr,
    },
    Spec {
        id: "png16-rec2020-pq-cicp",
        description: "16-bit PNG, Rec.2020 PQ declared by cICP only, highlights up to 8120 cd/m².",
        container: Container::Png,
        sample_type: SampleType::U16,
        primaries: SourcePrimaries::Rec2020,
        declaration: Declaration::Cicp {
            primaries: 9,
            transfer: 16,
        },
        range: Range::Hdr { peak: 40.0 },
    },
    Spec {
        id: "png16-rec2020-hlg-cicp",
        description: "16-bit PNG, Rec.2020 HLG declared by cICP only, highlights up to about 995 cd/m².",
        container: Container::Png,
        sample_type: SampleType::U16,
        primaries: SourcePrimaries::Rec2020,
        declaration: Declaration::Cicp {
            primaries: 9,
            transfer: 18,
        },
        range: Range::Hdr { peak: 4.9 },
    },
    Spec {
        id: "tiff16-prophoto-icc",
        description: "16-bit TIFF, ProPhoto RGB ICC profile (D50, gamma 1.8), the common photo export.",
        container: Container::Tiff,
        sample_type: SampleType::U16,
        primaries: SourcePrimaries::ProPhoto,
        declaration: Declaration::Icc {
            profile: IccProfile::ProPhoto,
        },
        range: Range::Sdr,
    },
    Spec {
        id: "tiff32f-linear-srgb-icc",
        description: "32-bit float TIFF, linear sRGB ICC profile, highlights to 100 and negative components.",
        container: Container::Tiff,
        sample_type: SampleType::F32,
        primaries: SourcePrimaries::Srgb,
        declaration: Declaration::Icc {
            profile: IccProfile::LinearSrgb,
        },
        range: Range::Float,
    },
    Spec {
        id: "exr16f-display-p3",
        description: "Half-float OpenEXR, Display P3 chromaticities, highlights to 100 and negative components.",
        container: Container::Exr,
        sample_type: SampleType::F16,
        primaries: SourcePrimaries::DisplayP3,
        declaration: Declaration::ExrChromaticities {
            primaries: SourcePrimaries::DisplayP3,
        },
        range: Range::Float,
    },
];

/// Builds every fixture.
///
/// # Errors
///
/// Returns an error when a chart value does not fit the fixture's samples or an encoder fails; both are bugs in
/// the generator, caught by its tests.
pub fn all() -> Result<Vec<Fixture>, FixtureError> {
    SPECS.iter().map(build).collect()
}

fn transfer_of(spec: &Spec) -> Result<Transfer, FixtureError> {
    match spec.declaration {
        Declaration::SrgbChunk => Ok(Transfer::Srgb),
        Declaration::Icc { profile } => profile.transfer(),
        Declaration::Cicp { transfer: 16, .. } => Ok(Transfer::Pq),
        Declaration::Cicp { transfer: 18, .. } => Ok(Transfer::Hlg),
        Declaration::Cicp { transfer, .. } => {
            Err(FixtureError::Unsupported(format!("cICP transfer {transfer}")))
        }
        Declaration::ExrChromaticities { .. } => Ok(Transfer::Linear),
    }
}

fn quantise(sample_type: SampleType, signal: Rgb) -> Result<Rgb, FixtureError> {
    Ok([
        sample_type.quantise(signal[0])?,
        sample_type.quantise(signal[1])?,
        sample_type.quantise(signal[2])?,
    ])
}

#[allow(clippy::cast_precision_loss, reason = "pixel indices are far below 2^52")]
fn build(spec: &Spec) -> Result<Fixture, FixtureError> {
    let transfer = transfer_of(spec)?;
    let to_working = spec.primaries.to_working()?;
    let mut signals = vec![[0.0; 3]; (WIDTH * HEIGHT) as usize];
    let mut patches = Vec::new();
    for (index, linear) in (0_u32..).zip(spec.range.patches()) {
        let stored = quantise(spec.sample_type, transfer.encode(linear))?;
        let working = mul_vec(&to_working, transfer.decode(stored));
        let (x, y) = chart::patch_origin(index);
        for row in y..y + PATCH {
            let start = (row * WIDTH + x) as usize;
            signals[start..start + PATCH as usize].fill(stored);
        }
        let hdr = Primaries::Rec2020.luminance(working) > 1.0 + 1e-9;
        patches.push(ExpectedPatch {
            index,
            x,
            y,
            source_linear: linear,
            working,
            hdr,
        });
    }
    let mut levels = BTreeSet::new();
    let mut levels_f16 = BTreeSet::new();
    for column in 0..WIDTH {
        let t = f64::from(column) / f64::from(WIDTH - 1);
        let signal = match spec.range.gradient() {
            Gradient::Signal { start, end } => [(end - start).mul_add(t, start); 3],
            Gradient::Linear { start, end } => transfer.encode([(end - start).mul_add(t, start); 3]),
        };
        let stored = quantise(spec.sample_type, signal)?;
        levels.insert(stored[1].to_bits());
        levels_f16.insert(f16::from_f64(mul_vec(&to_working, transfer.decode(stored))[1]).to_bits());
        for row in GRADIENT_ROWS {
            signals[(row * WIDTH + column) as usize] = stored;
        }
    }
    let bytes = match spec.container {
        Container::Png => encode_png(spec, &signals)?,
        Container::Tiff => encode_tiff(spec, &signals)?,
        Container::Exr => encode_exr(spec, &signals)?,
    };
    Ok(Fixture {
        id: spec.id,
        description: spec.description,
        container: spec.container,
        sample_type: spec.sample_type,
        primaries: spec.primaries,
        transfer,
        declaration: spec.declaration,
        width: WIDTH,
        height: HEIGHT,
        patches,
        gradient_levels: levels.len(),
        gradient_levels_f16: levels_f16.len(),
        bytes,
        signals,
    })
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "quantised signals are exact multiples of 1/255 or 1/65535 in [0, 1]"
)]
fn integer_samples(signals: &[Rgb], max: f64) -> impl Iterator<Item = u16> + '_ {
    signals.iter().flatten().map(move |&v| (v * max).round() as u16)
}

fn encode_png(spec: &Spec, signals: &[Rgb]) -> Result<Vec<u8>, FixtureError> {
    let mut info = png::Info::with_size(WIDTH, HEIGHT);
    info.color_type = png::ColorType::Rgb;
    let data: Vec<u8> = match spec.sample_type {
        SampleType::U8 => {
            info.bit_depth = png::BitDepth::Eight;
            integer_samples(signals, f64::from(u8::MAX))
                .map(|v| u8::try_from(v).unwrap_or(u8::MAX))
                .collect()
        }
        SampleType::U16 => {
            info.bit_depth = png::BitDepth::Sixteen;
            integer_samples(signals, f64::from(u16::MAX))
                .flat_map(u16::to_be_bytes)
                .collect()
        }
        other => return Err(FixtureError::Unsupported(format!("PNG with {other:?} samples"))),
    };
    match spec.declaration {
        Declaration::SrgbChunk => info.srgb = Some(png::SrgbRenderingIntent::Perceptual),
        Declaration::Icc { profile } => info.icc_profile = Some(Cow::Owned(profile.bytes()?)),
        Declaration::Cicp { .. } => {}
        Declaration::ExrChromaticities { .. } => {
            return Err(FixtureError::Unsupported(
                "EXR chromaticities in a PNG".to_owned(),
            ));
        }
    }
    let mut out = Vec::new();
    let mut writer = png::Encoder::with_info(&mut out, info)?.write_header()?;
    if let Declaration::Cicp { primaries, transfer } = spec.declaration {
        writer.write_chunk(png::chunk::cICP, &[primaries, transfer, 0, 1])?;
    }
    writer.write_image_data(&data)?;
    writer.finish()?;
    Ok(out)
}

fn encode_tiff(spec: &Spec, signals: &[Rgb]) -> Result<Vec<u8>, FixtureError> {
    let Declaration::Icc { profile } = spec.declaration else {
        return Err(FixtureError::Unsupported(
            "TIFF fixtures embed an ICC profile".to_owned(),
        ));
    };
    let icc = profile.bytes()?;
    let mut out = Cursor::new(Vec::new());
    let mut encoder = TiffEncoder::new(&mut out)?;
    match spec.sample_type {
        SampleType::U16 => {
            let data: Vec<u16> = integer_samples(signals, f64::from(u16::MAX)).collect();
            let mut image = encoder.new_image::<colortype::RGB16>(WIDTH, HEIGHT)?;
            image.encoder().write_tag(Tag::IccProfile, &icc[..])?;
            image.write_data(&data)?;
        }
        SampleType::F32 => {
            #[allow(
                clippy::cast_possible_truncation,
                reason = "the signals were quantised to f32"
            )]
            let data: Vec<f32> = signals.iter().flatten().map(|&v| v as f32).collect();
            let mut image = encoder.new_image::<colortype::RGB32Float>(WIDTH, HEIGHT)?;
            image.encoder().write_tag(Tag::IccProfile, &icc[..])?;
            image.write_data(&data)?;
        }
        other => return Err(FixtureError::Unsupported(format!("TIFF with {other:?} samples"))),
    }
    Ok(out.into_inner())
}

fn encode_exr(spec: &Spec, signals: &[Rgb]) -> Result<Vec<u8>, FixtureError> {
    let Declaration::ExrChromaticities { primaries } = spec.declaration else {
        return Err(FixtureError::Unsupported(
            "EXR fixtures declare chromaticities".to_owned(),
        ));
    };
    let [red, green, blue, white] = match primaries {
        SourcePrimaries::Srgb => Primaries::Srgb.chromaticities(),
        SourcePrimaries::DisplayP3 => Primaries::DisplayP3.chromaticities(),
        SourcePrimaries::Rec2020 => Primaries::Rec2020.chromaticities(),
        SourcePrimaries::ProPhoto => return Err(FixtureError::Unsupported("ProPhoto EXR".to_owned())),
    };
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the attribute stores f32 chromaticities"
    )]
    let xy = |c: [f64; 2]| Vec2(c[0] as f32, c[1] as f32);
    let width = WIDTH as usize;
    let channels = SpecificChannels::rgb(|position: Vec2<usize>| {
        let pixel = signals[position.y() * width + position.x()];
        (
            f16::from_f64(pixel[0]),
            f16::from_f64(pixel[1]),
            f16::from_f64(pixel[2]),
        )
    });
    let layer = Layer::new(
        (width, HEIGHT as usize),
        LayerAttributes::default(),
        Encoding::SMALL_LOSSLESS,
        channels,
    );
    let mut image = Image::from_layer(layer);
    image.attributes.chromaticities = Some(exr::meta::attribute::Chromaticities {
        red: xy(red),
        green: xy(green),
        blue: xy(blue),
        white: xy(white),
    });
    let mut out = Cursor::new(Vec::new());
    image.write().non_parallel().to_buffered(&mut out)?;
    Ok(out.into_inner())
}
