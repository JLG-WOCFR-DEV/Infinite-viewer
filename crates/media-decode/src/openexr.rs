//! `OpenEXR` through the `exr` crate, for its `chromaticities`, at the largest resolution of the first part.
//!
//! Channels are chosen by name. R, G and B are colour; a missing one is 0, as in `OpenEXR`'s RGBA interface. A part
//! with only Y, or with a single other channel (the lone G of `WideFloatRange`), is grey, as `ImageIO` and
//! `OpenImageIO` show it. A is alpha. `OpenEXR` stores colour premultiplied by alpha; the working space holds
//! straight alpha, so it is divided out.
//!
//! Luminance and chroma (Y, RY, BY) are rebuilt by `ImageIO` on macOS, which reads them with `OpenEXR`: `exr` 1.74
//! refuses chroma subsampling while it validates the header. Its float samples are taken before any colour
//! matching, with the chromaticities this module reads from the header: `ImageIO` labels XYZ chromaticities as D50
//! CIE XYZ, and `ColorSync` would adapt a white the file does not intend. Elsewhere such a file is refused.

use std::io::Cursor;

use color_management::{Declaration, FormatDefault, resolve};
use decoded_image::{SourceEncoding, f16};
use exr::meta::attribute::SampleType;
use exr::prelude::{ReadChannels, ReadLayers};
use image::metadata::Orientation;

use crate::raster::{Raster, Samples, Source};
use crate::{DecodeError, Limits};

#[cfg(test)]
mod tests;

/// The chromaticities attribute: red, green, blue and white `(x, y)`.
type Chromaticities = [[f32; 2]; 4];

/// The first part of an `OpenEXR` file at its largest resolution, with its `chromaticities`.
pub fn exr(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let exr_error = |e: exr::error::Error| DecodeError::Exr(e.to_string());
    if let Some(header) = Header::read(bytes).filter(Header::has_chroma) {
        return luminance_chroma(bytes, &header, limits);
    }
    let meta = exr::meta::MetaData::read_from_buffered(Cursor::new(bytes), false).map_err(exr_error)?;
    let first = meta
        .headers
        .first()
        .ok_or(DecodeError::Layout("OpenEXR without a layer"))?;
    let size = first.layer_size;
    limits.check(
        u32::try_from(size.width()).map_err(|_| DecodeError::Layout("OpenEXR width"))?,
        u32::try_from(size.height()).map_err(|_| DecodeError::Layout("OpenEXR height"))?,
    )?;
    let names: Vec<String> = first.channels.list.iter().map(|c| c.name.to_string()).collect();
    let selection = Selection::from_names(&names)?;
    let (raster, half) = if keeps_half_floats(&first.channels, &selection) {
        let (width, height, samples) = rgb_half(bytes)?;
        (Raster::new(width, height, 3, Samples::F16(samples))?, true)
    } else {
        // The RGBA reader always yields four channels, with A at 1 when the file has none.
        let ((width, height, mut samples, half), channels) = if selection.is_full_rgb() {
            (rgba(bytes)?, 4)
        } else {
            (any_channels(bytes, &selection)?, selection.channels())
        };
        if selection.alpha.is_some() {
            unpremultiply(&mut samples, channels);
        }
        (Raster::new(width, height, channels, Samples::F32(samples))?, half)
    };
    let declaration = first.shared_attributes.chromaticities.map_or(
        Declaration::Absent(FormatDefault::LinearRec709),
        |c| {
            Declaration::Chromaticities([
                [c.red.x(), c.red.y()],
                [c.green.x(), c.green.y()],
                [c.blue.x(), c.blue.y()],
                [c.white.x(), c.white.y()],
            ])
        },
    );
    let resolved = resolve(declaration);
    let encoding = SourceEncoding::new(
        "openexr",
        if half { 16 } else { 32 },
        true,
        resolved.signal(),
        None,
    )?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation: Orientation::NoTransforms,
            gain_map: None,
        },
    ))
}

/// Whether the part stores R, G and B as half floats and has no alpha: [`rgb_half`] then keeps them as stored.
/// Alpha rules it out, since dividing it out of the colour gives values a half float does not hold.
fn keeps_half_floats(channels: &exr::meta::attribute::ChannelList, selection: &Selection) -> bool {
    let stored_as_half = |name: &str| {
        channels
            .list
            .iter()
            .any(|channel| channel.name == *name && channel.sample_type == SampleType::F16)
    };
    selection.is_full_rgb() && selection.alpha.is_none() && ["R", "G", "B"].into_iter().all(stored_as_half)
}

/// [`keeps_half_floats`] for the channels of a header, as the probe reads them. A part whose channels this module
/// cannot map does not.
pub fn keeps_half_floats_of(channels: &exr::meta::attribute::ChannelList) -> bool {
    let names: Vec<String> = channels.list.iter().map(|c| c.name.to_string()).collect();
    Selection::from_names(&names).is_ok_and(|selection| keeps_half_floats(channels, &selection))
}

/// R, G and B of a part that stores all three as half floats and has no alpha, kept as the file's half floats
/// (lot B2): 6 bytes a pixel, where widening them to four `f32` channels takes 16. The values are the same, a half
/// float widens exactly, and an image without alpha is opaque either way.
fn rgb_half(bytes: &[u8]) -> Result<(u32, u32, Vec<u16>), DecodeError> {
    let image = exr::prelude::read()
        .no_deep_data()
        .largest_resolution_level()
        .rgb_channels(
            |resolution, _| (resolution.width(), vec![0_u16; resolution.area() * 3]),
            |(row, samples): &mut (usize, Vec<u16>), position, (r, g, b): (f16, f16, f16)| {
                let start = (position.y() * *row + position.x()) * 3;
                samples[start..start + 3].copy_from_slice(&[r.to_bits(), g.to_bits(), b.to_bits()]);
            },
        )
        .first_valid_layer()
        .all_attributes()
        .from_buffered(Cursor::new(bytes))
        .map_err(|e| DecodeError::Exr(e.to_string()))?;
    let size = image.layer_data.size;
    let (width, height) = dimensions(size.width(), size.height())?;
    Ok((width, height, image.layer_data.channel_data.pixels.1))
}

/// R, G, B and the optional A through the `exr` crate's RGBA reader, which fills a missing A with 1.
fn rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<f32>, bool), DecodeError> {
    let image = exr::prelude::read()
        .no_deep_data()
        .largest_resolution_level()
        .rgba_channels(
            |resolution, _| (resolution.width(), vec![0.0_f32; resolution.area() * 4]),
            |(row, samples): &mut (usize, Vec<f32>), position, rgba: (f32, f32, f32, f32)| {
                let start = (position.y() * *row + position.x()) * 4;
                samples[start..start + 4].copy_from_slice(&<[f32; 4]>::from(rgba));
            },
        )
        .first_valid_layer()
        .all_attributes()
        .from_buffered(Cursor::new(bytes))
        .map_err(|e| DecodeError::Exr(e.to_string()))?;
    let channels = &image.layer_data.channel_data.channels;
    let half = [&channels.0, &channels.1, &channels.2]
        .iter()
        .all(|channel| channel.sample_type == SampleType::F16);
    let size = image.layer_data.size;
    let (width, height) = dimensions(size.width(), size.height())?;
    Ok((width, height, image.layer_data.channel_data.pixels.1, half))
}

/// Any other selection: every channel of the first part, interleaved as `selection` maps them.
fn any_channels(bytes: &[u8], selection: &Selection) -> Result<(u32, u32, Vec<f32>, bool), DecodeError> {
    let image = exr::prelude::read()
        .no_deep_data()
        .largest_resolution_level()
        .all_channels()
        .first_valid_layer()
        .all_attributes()
        .from_buffered(Cursor::new(bytes))
        .map_err(|e| DecodeError::Exr(e.to_string()))?;
    let layer = &image.layer_data;
    let list = &layer.channel_data.list;
    let find = |name: &str| list.iter().find(|channel| channel.name == *name);
    let sources: Vec<Option<_>> = selection
        .sources
        .iter()
        .map(|name| name.as_deref().and_then(find))
        .collect();
    let pixels = layer.size.area();
    let channels = sources.len();
    let mut samples = vec![0.0_f32; pixels * channels];
    for (c, source) in sources.iter().enumerate() {
        let Some(source) = source else { continue };
        for (pixel, value) in samples
            .iter_mut()
            .skip(c)
            .step_by(channels)
            .take(pixels)
            .enumerate()
        {
            *value = source.sample_data.value_by_flat_index(pixel).to_f32();
        }
    }
    let half = sources
        .iter()
        .take(selection.colour)
        .flatten()
        .all(|channel| matches!(channel.sample_data, exr::prelude::FlatSamples::F16(_)));
    let (width, height) = dimensions(layer.size.width(), layer.size.height())?;
    Ok((width, height, samples, half))
}

/// Which channel feeds each output channel: grey or R, G, B, then alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Selection {
    /// One name per output channel; `None` for a missing colour channel, read as 0.
    sources: Vec<Option<String>>,
    /// 1 for grey, 3 for RGB.
    colour: usize,
    alpha: Option<String>,
}

impl Selection {
    fn from_names(names: &[String]) -> Result<Self, DecodeError> {
        let has = |name: &str| names.iter().any(|n| n == name);
        let pick = |name: &str| has(name).then(|| name.to_owned());
        let alpha = pick("A");
        let rgb = ["R", "G", "B"].map(pick);
        let present = rgb.iter().flatten().count();
        let others: Vec<&String> = names.iter().filter(|n| n.as_str() != "A").collect();
        let mut sources = match (present, has("Y"), others.as_slice()) {
            (1, false, _) => vec![rgb.into_iter().flatten().next()],
            (2 | 3, _, _) => rgb.to_vec(),
            (_, true, _) => vec![pick("Y")],
            (0, false, [single]) => vec![Some((*single).clone())],
            _ => {
                return Err(DecodeError::Exr(
                    "no R, G, B, Y or single channel in the first part".to_owned(),
                ));
            }
        };
        let colour = sources.len();
        if let Some(alpha) = &alpha {
            sources.push(Some(alpha.clone()));
        }
        Ok(Self {
            sources,
            colour,
            alpha,
        })
    }

    fn is_full_rgb(&self) -> bool {
        self.colour == 3 && self.sources.iter().take(3).all(Option::is_some)
    }

    const fn channels(&self) -> usize {
        self.sources.len()
    }
}

/// Divides colour by alpha where alpha is positive.
fn unpremultiply(samples: &mut [f32], channels: usize) {
    for pixel in samples.chunks_exact_mut(channels) {
        let (colour, alpha) = pixel.split_at_mut(channels - 1);
        if alpha[0] > 0.0 {
            for value in colour {
                *value /= alpha[0];
            }
        }
    }
}

fn dimensions(width: usize, height: usize) -> Result<(u32, u32), DecodeError> {
    Ok((
        u32::try_from(width).map_err(|_| DecodeError::Layout("OpenEXR width"))?,
        u32::try_from(height).map_err(|_| DecodeError::Layout("OpenEXR height"))?,
    ))
}

/// Luminance and chroma, rebuilt by `ImageIO`.
#[cfg(target_os = "macos")]
fn luminance_chroma(bytes: &[u8], header: &Header, limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let decoded = atlas_platform_image_codec::decode_apple_float_samples(bytes, limits.max_pixels)
        .map_err(|e| DecodeError::Platform(e.to_string()))?;
    let channels = usize::from(decoded.channels);
    if !matches!(channels, 3 | 4) {
        return Err(DecodeError::Exr(
            "ImageIO rebuilt luminance and chroma as grey".to_owned(),
        ));
    }
    // `OpenEXR` colour is premultiplied whatever `ImageIO` reports: it labels the alpha of these files straight.
    let mut samples = decoded.samples;
    if channels == 4 {
        unpremultiply(&mut samples, channels);
    }
    let raster = Raster::new(decoded.width, decoded.height, channels, Samples::F32(samples))?;
    let declaration = header.chromaticities.map_or(
        Declaration::Absent(FormatDefault::LinearRec709),
        Declaration::Chromaticities,
    );
    let resolved = resolve(declaration);
    let bits = if header.all_half { 16 } else { 32 };
    let encoding = SourceEncoding::new("openexr", bits, true, resolved.signal(), None)?;
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation: Orientation::NoTransforms,
            gain_map: None,
        },
    ))
}

#[cfg(not(target_os = "macos"))]
fn luminance_chroma(_: &[u8], _: &Header, _: Limits) -> Result<(Raster, Source), DecodeError> {
    Err(DecodeError::Exr(
        "luminance and chroma (Y, RY, BY) are decoded through ImageIO, on macOS only".to_owned(),
    ))
}

/// What this module reads from the first header itself: `exr` refuses the whole header when chroma is
/// subsampled.
#[derive(Debug, Clone, PartialEq)]
struct Header {
    /// Channel names, in file order.
    channels: Vec<String>,
    all_half: bool,
    chromaticities: Option<Chromaticities>,
}

impl Header {
    /// The magic number, then the version field.
    const MAGIC: [u8; 4] = [0x76, 0x2f, 0x31, 0x01];

    /// Attributes are a null-terminated name and type, a little-endian `i32` size and the value; an empty name
    /// ends the header (`OpenEXR` file layout).
    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.get(..4)? != Self::MAGIC {
            return None;
        }
        let mut rest = bytes.get(8..)?;
        let mut header = Self {
            channels: Vec::new(),
            all_half: true,
            chromaticities: None,
        };
        loop {
            let (name, tail) = split_string(rest)?;
            if name.is_empty() {
                return Some(header);
            }
            let (kind, tail) = split_string(tail)?;
            let size = usize::try_from(i32::from_le_bytes(tail.get(..4)?.try_into().ok()?)).ok()?;
            let value = tail.get(4..4 + size)?;
            rest = &tail[4 + size..];
            match (name, kind) {
                (b"channels", b"chlist") => header.read_channels(value)?,
                (b"chromaticities", b"chromaticities") if size == 32 => {
                    let float = |i: usize| -> Option<f32> {
                        Some(f32::from_le_bytes(value.get(i * 4..i * 4 + 4)?.try_into().ok()?))
                    };
                    header.chromaticities = Some([
                        [float(0)?, float(1)?],
                        [float(2)?, float(3)?],
                        [float(4)?, float(5)?],
                        [float(6)?, float(7)?],
                    ]);
                }
                _ => {}
            }
        }
    }

    /// A channel is its null-terminated name, pixel type (`i32`), linear flag, three reserved bytes and x and y
    /// sampling (`i32`); an empty name ends the list.
    fn read_channels(&mut self, mut value: &[u8]) -> Option<()> {
        loop {
            let (name, tail) = split_string(value)?;
            if name.is_empty() {
                return Some(());
            }
            let pixel_type = i32::from_le_bytes(tail.get(..4)?.try_into().ok()?);
            self.all_half &= pixel_type == 1;
            self.channels.push(String::from_utf8_lossy(name).into_owned());
            value = tail.get(16..)?;
        }
    }

    /// Luminance and chroma channels, subsampled or not.
    fn has_chroma(&self) -> bool {
        self.channels.iter().any(|name| name == "RY" || name == "BY")
    }
}

/// Splits a null-terminated string off the front of `bytes`.
fn split_string(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = bytes.iter().position(|&byte| byte == 0)?;
    Some((&bytes[..end], &bytes[end + 1..]))
}
