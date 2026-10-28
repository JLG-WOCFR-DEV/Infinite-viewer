//! Decode benchmark sources (phase 2, P2.2 and P2.6): large images built in memory, one per conversion path.
//!
//! Each source is a deterministic pattern (gradients plus a hash, so the codecs cannot shortcut flat areas) encoded
//! the way a camera or an editor would: 8-bit sRGB PNG, 16-bit Display P3 PNG by ICC, 16-bit PQ PNG by `cICP`, float
//! TIFF and 8-bit JPEG. The harness times `media_decode::decode_working` on each; no photo is involved.

use std::io::Cursor;

use image::ImageEncoder;
use moxcms::ColorProfile;

use crate::FixtureError;

/// One benchmark source.
pub struct BenchSource {
    pub id: &'static str,
    pub description: &'static str,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

/// A value in [0, 1] for channel `c` of pixel `(x, y)`: smooth gradients with a little hashed noise.
#[allow(clippy::cast_precision_loss, reason = "coordinates stay far below 2^24")]
fn pattern(x: u32, y: u32, c: u32, width: u32, height: u32) -> f64 {
    let hash = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77) ^ c.wrapping_mul(0xc2b2_ae3d);
    let noise = f64::from(hash >> 24) / 255.0;
    let gradient = match c {
        0 => f64::from(x) / f64::from(width.max(2) - 1),
        1 => f64::from(y) / f64::from(height.max(2) - 1),
        _ => f64::from(x + y) / f64::from(width + height),
    };
    0.9f64.mul_add(gradient, 0.1 * noise)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the pattern is in [0, 1], so the scaled code fits the sample type"
)]
fn samples_u8(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        for x in 0..width {
            for c in 0..3 {
                out.push((pattern(x, y, c, width, height) * 255.0).round() as u8);
            }
        }
    }
    out
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the pattern is in [0, 1], so the scaled code fits the sample type"
)]
fn samples_u16_be(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(width as usize * height as usize * 6);
    for y in 0..height {
        for x in 0..width {
            for c in 0..3 {
                let code = (pattern(x, y, c, width, height) * 65_535.0).round() as u16;
                out.extend_from_slice(&code.to_be_bytes());
            }
        }
    }
    out
}

fn png(
    width: u32,
    height: u32,
    sixteen: bool,
    configure: impl FnOnce(&mut png::Info<'_>),
    chunks: &[([u8; 4], &[u8])],
) -> Result<Vec<u8>, FixtureError> {
    let mut info = png::Info::with_size(width, height);
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = if sixteen {
        png::BitDepth::Sixteen
    } else {
        png::BitDepth::Eight
    };
    configure(&mut info);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::with_info(&mut out, info)?;
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    for (name, data) in chunks {
        writer.write_chunk(png::chunk::ChunkType(*name), data)?;
    }
    let data = if sixteen {
        samples_u16_be(width, height)
    } else {
        samples_u8(width, height)
    };
    writer.write_image_data(&data)?;
    writer.finish()?;
    Ok(out)
}

/// The benchmark sources at `width × height`.
///
/// # Errors
///
/// Returns a [`FixtureError`] when an encoder fails.
pub fn sources(width: u32, height: u32) -> Result<Vec<BenchSource>, FixtureError> {
    let mut p3 = ColorProfile::new_display_p3();
    p3.cicp = None;
    let p3 = p3
        .encode()
        .map_err(|error| FixtureError::Icc(error.to_string()))?;
    let float: Vec<f32> = {
        let mut out = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height {
            for x in 0..width {
                for c in 0..3 {
                    #[allow(clippy::cast_possible_truncation, reason = "the TIFF stores f32 samples")]
                    let value = (pattern(x, y, c, width, height) * 4.0) as f32;
                    out.push(value);
                }
            }
        }
        out
    };
    // The TIFF encoder takes the samples as native-order bytes.
    let float_bytes: Vec<u8> = float.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let mut tiff = Vec::new();
    image::codecs::tiff::TiffEncoder::new(Cursor::new(&mut tiff))
        .write_image(&float_bytes, width, height, image::ExtendedColorType::Rgb32F)
        .map_err(|error| FixtureError::Unsupported(error.to_string()))?;
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .write_image(
            &samples_u8(width, height),
            width,
            height,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| FixtureError::Unsupported(error.to_string()))?;
    Ok(vec![
        BenchSource {
            id: "png8-srgb",
            description: "8-bit RGB PNG with an sRGB chunk: per-channel sRGB curve, then a matrix",
            width,
            height,
            bytes: png(
                width,
                height,
                false,
                |info| info.srgb = Some(png::SrgbRenderingIntent::Perceptual),
                &[],
            )?,
        },
        BenchSource {
            id: "png16-display-p3-icc",
            description: "16-bit RGB PNG with a Display P3 matrix-shaper ICC profile",
            width,
            height,
            bytes: png(
                width,
                height,
                true,
                |info| info.icc_profile = Some(p3.into()),
                &[],
            )?,
        },
        BenchSource {
            id: "png16-rec2020-pq-cicp",
            description: "16-bit RGB PNG declared Rec.2020 PQ by cICP",
            width,
            height,
            bytes: png(width, height, true, |_| {}, &[(*b"cICP", &[9, 16, 0, 1])])?,
        },
        BenchSource {
            id: "tiff32f-linear",
            description: "32-bit float RGB TIFF without a profile: linear Rec.709, values up to 4",
            width,
            height,
            bytes: tiff,
        },
        BenchSource {
            id: "jpeg8-srgb",
            description: "8-bit JPEG (quality 90) without a profile: sRGB by default",
            width,
            height,
            bytes: jpeg,
        },
    ])
}
