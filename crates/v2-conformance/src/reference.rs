//! Full-precision reading of the fixtures with the encoders' own crates.
//!
//! This is not a v2 decoder: it uses what the generator knows about each fixture (primaries and transfer) instead
//! of interpreting the file's colour metadata. It proves the bytes hold the samples the expectations were computed
//! from, and gives the harness a row that must measure zero error.

use std::io::Cursor;

use atlas_color_core::matrix::{Rgb, mul_vec};
use exr::prelude::{ReadChannels, ReadLayers};
use moxcms::ColorProfile;
use serde::Serialize;
use tiff::decoder::{Decoder as TiffDecoder, DecodingResult};
use tiff::tags::Tag;

use crate::FixtureError;
use crate::fixtures::{Container, Fixture};
use crate::measure::WorkingImage;

/// The colour declarations found in a fixture's bytes.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Declared {
    pub srgb_chunk: bool,
    pub cicp: Option<[u8; 4]>,
    /// Size of the embedded ICC profile, which `moxcms` could parse.
    pub icc_bytes: Option<usize>,
    pub exr_chromaticities: Option<[[f32; 2]; 4]>,
}

/// What the reader found in a fixture's bytes.
#[derive(Debug, Clone)]
pub struct SourceRead {
    /// Stored samples as f64 signals.
    pub signals: Vec<Rgb>,
    pub declared: Declared,
    /// The embedded ICC profile, when there is one.
    pub icc_profile: Option<Vec<u8>>,
}

/// Reads a fixture's samples and declarations.
///
/// # Errors
///
/// Returns an error when the bytes cannot be decoded or hold an unexpected sample layout.
pub fn read(fixture: &Fixture) -> Result<SourceRead, FixtureError> {
    match fixture.container {
        Container::Png => read_png(&fixture.bytes),
        Container::Tiff => read_tiff(&fixture.bytes),
        Container::Exr => read_exr(&fixture.bytes),
    }
}

/// Stored samples as f64 signals, and the declarations found.
///
/// # Errors
///
/// Same as [`read`].
pub fn read_signals(fixture: &Fixture) -> Result<(Vec<Rgb>, Declared), FixtureError> {
    read(fixture).map(|read| (read.signals, read.declared))
}

/// The fixture decoded to the working space at full precision.
///
/// # Errors
///
/// Same as [`read_signals`], plus [`FixtureError::Matrix`] from the primaries conversion.
pub fn decode(fixture: &Fixture) -> Result<WorkingImage, FixtureError> {
    let (signals, _) = read_signals(fixture)?;
    let to_working = fixture.primaries.to_working()?;
    let pixels = signals
        .into_iter()
        .map(|signal| mul_vec(&to_working, fixture.transfer.decode(signal)))
        .collect();
    Ok(WorkingImage {
        width: fixture.width,
        height: fixture.height,
        pixels,
    })
}

fn triples(values: impl Iterator<Item = f64>) -> Vec<Rgb> {
    let values: Vec<f64> = values.collect();
    values
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| [c[0], c[1], c[2]])
        .collect()
}

fn parse_icc(bytes: &[u8]) -> Result<usize, FixtureError> {
    ColorProfile::new_from_slice(bytes).map_err(|error| FixtureError::Icc(error.to_string()))?;
    Ok(bytes.len())
}

fn read_png(bytes: &[u8]) -> Result<SourceRead, FixtureError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let mut reader = decoder.read_info()?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| FixtureError::Unsupported("PNG size".to_owned()))?;
    let mut buffer = vec![0; size];
    let frame = reader.next_frame(&mut buffer)?;
    buffer.truncate(frame.buffer_size());
    let info = reader.info();
    let cicp = info.coding_independent_code_points.map(|c| {
        [
            c.color_primaries,
            c.transfer_function,
            c.matrix_coefficients,
            u8::from(c.is_video_full_range_image),
        ]
    });
    let icc_profile = info.icc_profile.as_deref().map(<[u8]>::to_vec);
    let declared = Declared {
        srgb_chunk: info.srgb.is_some(),
        cicp,
        icc_bytes: icc_profile.as_deref().map(parse_icc).transpose()?,
        exr_chromaticities: None,
    };
    let signals = match frame.bit_depth {
        png::BitDepth::Eight => triples(buffer.iter().map(|&v| f64::from(v) / f64::from(u8::MAX))),
        png::BitDepth::Sixteen => triples(
            buffer
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| f64::from(u16::from_be_bytes([b[0], b[1]])) / f64::from(u16::MAX)),
        ),
        other => return Err(FixtureError::Unsupported(format!("PNG bit depth {other:?}"))),
    };
    Ok(SourceRead {
        signals,
        declared,
        icc_profile,
    })
}

fn read_tiff(bytes: &[u8]) -> Result<SourceRead, FixtureError> {
    let mut decoder = TiffDecoder::new(Cursor::new(bytes))?;
    let icc: Vec<u8> = decoder.get_tag_u8_vec(Tag::IccProfile)?;
    let declared = Declared {
        icc_bytes: Some(parse_icc(&icc)?),
        ..Declared::default()
    };
    let signals = match decoder.read_image()? {
        DecodingResult::U16(values) => {
            triples(values.into_iter().map(|v| f64::from(v) / f64::from(u16::MAX)))
        }
        DecodingResult::F32(values) => triples(values.into_iter().map(f64::from)),
        _ => return Err(FixtureError::Unsupported("TIFF sample type".to_owned())),
    };
    Ok(SourceRead {
        signals,
        declared,
        icc_profile: Some(icc),
    })
}

fn read_exr(bytes: &[u8]) -> Result<SourceRead, FixtureError> {
    let image = exr::prelude::read()
        .no_deep_data()
        .largest_resolution_level()
        .rgb_channels(
            |resolution, _| (resolution.width(), vec![[0.0_f64; 3]; resolution.area()]),
            |(width, pixels): &mut (usize, Vec<Rgb>), position, (r, g, b): (f32, f32, f32)| {
                pixels[position.y() * *width + position.x()] = [f64::from(r), f64::from(g), f64::from(b)];
            },
        )
        .first_valid_layer()
        .all_attributes()
        .from_buffered(Cursor::new(bytes))?;
    let exr_chromaticities = image.attributes.chromaticities.map(|c| {
        [
            [c.red.x(), c.red.y()],
            [c.green.x(), c.green.y()],
            [c.blue.x(), c.blue.y()],
            [c.white.x(), c.white.y()],
        ]
    });
    let declared = Declared {
        exr_chromaticities,
        ..Declared::default()
    };
    Ok(SourceRead {
        signals: image.layer_data.channel_data.pixels.1,
        declared,
        icc_profile: None,
    })
}
