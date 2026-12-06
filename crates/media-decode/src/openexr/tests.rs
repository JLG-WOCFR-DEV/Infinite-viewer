use std::error::Error;

use std::io::Cursor;

use decoded_image::f16;
use exr::prelude::{Encoding, Image, Layer, LayerAttributes, SpecificChannels, Vec2, WritableImage};

use super::{Header, Selection, exr, keeps_half_floats, rgb_half, rgba};
use crate::Limits;
use crate::raster::{Raster, Samples, finish};

type TestResult = Result<(), Box<dyn Error>>;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn sources(list: &[&str]) -> Result<Vec<Option<String>>, Box<dyn Error>> {
    Ok(Selection::from_names(&names(list))?.sources)
}

#[test]
fn channels_are_chosen_by_name() -> TestResult {
    let some = |name: &str| Some(name.to_owned());
    assert!(Selection::from_names(&names(&["A", "B", "G", "R"]))?.is_full_rgb());
    // A missing colour channel reads as 0, as in OpenEXR's RGBA interface.
    assert_eq!(sources(&["G", "R"])?, [some("R"), some("G"), None]);
    // A lone colour channel, luminance, or any single channel is grey.
    assert_eq!(sources(&["G"])?, [some("G")]);
    assert_eq!(sources(&["A", "Y"])?, [some("Y"), some("A")]);
    assert_eq!(sources(&["Z"])?, [some("Z")]);
    assert!(Selection::from_names(&names(&["Z", "depth"])).is_err());
    assert!(Selection::from_names(&names(&["A"])).is_err());
    Ok(())
}

/// An attribute: name and type, null-terminated, then a little-endian size and the value.
fn attribute(name: &str, kind: &str, value: &[u8]) -> Vec<u8> {
    let mut out = [name.as_bytes(), b"\0", kind.as_bytes(), b"\0"].concat();
    out.extend_from_slice(&i32::try_from(value.len()).unwrap_or(i32::MAX).to_le_bytes());
    out.extend_from_slice(value);
    out
}

fn channel(name: &str, pixel_type: i32, sampling: i32) -> Vec<u8> {
    let mut out = [name.as_bytes(), b"\0"].concat();
    out.extend_from_slice(&pixel_type.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&sampling.to_le_bytes());
    out.extend_from_slice(&sampling.to_le_bytes());
    out
}

#[test]
fn the_header_is_read_even_when_chroma_is_subsampled() -> TestResult {
    let mut list = [channel("BY", 1, 2), channel("RY", 1, 2), channel("Y", 1, 1)].concat();
    list.push(0);
    let chromaticities: Vec<u8> = [1.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.333, 0.333]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut bytes = [0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0].to_vec();
    bytes.extend(attribute("channels", "chlist", &list));
    bytes.extend(attribute("owner", "string", b"test"));
    bytes.extend(attribute("chromaticities", "chromaticities", &chromaticities));
    bytes.push(0);
    let header = Header::read(&bytes).ok_or("header not read")?;
    assert_eq!(header.channels, ["BY", "RY", "Y"]);
    assert!(header.all_half && header.has_chroma());
    assert_eq!(
        header.chromaticities,
        Some([[1.0, 0.0], [0.0, 1.0], [0.0, 0.0], [0.333, 0.333]])
    );
    // A truncated header or another magic number is not read.
    assert_eq!(Header::read(&bytes[..bytes.len() - 20]), None);
    assert_eq!(Header::read(b"\x89PNG\r\n\x1a\n"), None);
    Ok(())
}

/// Half floats a renderer may meet: both zeros, subnormals, values below 0 and far above 1, the largest finite
/// one, infinities and a NaN.
const HALVES: [u16; 12] = [
    0x0000, 0x8000, 0x0001, 0x03ff, 0x3800, 0x3c00, 0xbc00, 0x4d00, 0x7bff, 0x7c00, 0xfc00, 0x7e00,
];

fn half_rgb_exr(width: usize, height: usize) -> Result<Vec<u8>, Box<dyn Error>> {
    let channels = SpecificChannels::rgb(|position: Vec2<usize>| {
        let at = position.y() * width + position.x();
        let half = |channel: usize| f16::from_bits(HALVES[(at + channel * 5) % HALVES.len()]);
        (half(0), half(1), half(2))
    });
    let layer = Layer::new(
        (width, height),
        LayerAttributes::default(),
        Encoding::FAST_LOSSLESS,
        channels,
    );
    let mut out = Cursor::new(Vec::new());
    Image::from_layer(layer).write().to_buffered(&mut out)?;
    Ok(out.into_inner())
}

fn keeps_half(bytes: &[u8]) -> Result<bool, Box<dyn Error>> {
    let meta = exr::meta::MetaData::read_from_buffered(Cursor::new(bytes), false)?;
    let first = meta.headers.first().ok_or("a part")?;
    let names: Vec<String> = first.channels.list.iter().map(|c| c.name.to_string()).collect();
    Ok(keeps_half_floats(
        &first.channels,
        &Selection::from_names(&names)?,
    ))
}

/// Whether a 3 × 2 part with these channels keeps its half floats. A macro, since each set of channels is its
/// own type.
macro_rules! keeps_half_with {
    ($channels:expr) => {{
        let layer = Layer::new(
            (3, 2),
            LayerAttributes::default(),
            Encoding::FAST_LOSSLESS,
            $channels,
        );
        let mut out = Cursor::new(Vec::new());
        Image::from_layer(layer).write().to_buffered(&mut out)?;
        keeps_half(&out.into_inner())?
    }};
}

/// Lot B2 keeps the half floats of an RGB part as they are stored instead of widening them to four `f32`
/// channels. The image must be the one the widened samples give, bit for bit, for every kind of half float.
#[test]
fn half_floats_kept_as_stored_give_the_image_of_the_widened_ones() -> TestResult {
    let (width, height) = (37, 23);
    let bytes = half_rgb_exr(width, height)?;
    assert!(keeps_half(&bytes)?);
    let (kept_width, kept_height, kept) = rgb_half(&bytes)?;
    // The half floats are the file's own, bit for bit, the NaN included.
    for (at, pixel) in kept.as_chunks::<3>().0.iter().enumerate() {
        let expected = [0, 1, 2].map(|channel| HALVES[(at + channel * 5) % HALVES.len()]);
        assert_eq!(*pixel, expected, "pixel {at}");
    }
    let (wide_width, wide_height, samples, half) = rgba(&bytes)?;
    assert!(half);
    assert!(samples.iter().any(|value| value.is_nan()));
    assert!(samples.contains(&f32::NEG_INFINITY));
    let kept = Raster::new(kept_width, kept_height, 3, Samples::F16(kept))?;
    let widened = Raster::new(wide_width, wide_height, 4, Samples::F32(samples))?;
    let (_, source) = exr(&bytes, Limits::default())?;
    let (_, same_source) = exr(&bytes, Limits::default())?;
    let from_kept = finish(&kept, source)?;
    let from_widened = finish(&widened, same_source)?;
    assert_eq!(from_kept.source().bits_per_sample(), 16);
    assert!(from_kept.pixels() == from_widened.pixels(), "the pixels differ");
    assert_eq!(from_kept, from_widened);
    // And the reader itself gives that image.
    let (raster, source) = exr(&bytes, Limits::default())?;
    assert_eq!(finish(&raster, source)?, from_widened);
    Ok(())
}

/// Alpha, or a colour channel stored as a 32-bit float, keeps the widened path.
#[test]
fn only_half_float_rgb_without_alpha_is_kept_as_stored() -> TestResult {
    let half = f16::from_f32(0.5);
    assert!(keeps_half_with!(SpecificChannels::rgb(move |_: Vec2<usize>| (
        half, half, half
    ))));
    assert!(!keeps_half_with!(SpecificChannels::rgba(
        move |_: Vec2<usize>| (half, half, half, half)
    )));
    assert!(!keeps_half_with!(SpecificChannels::rgb(move |_: Vec2<usize>| (
        half, 0.5_f32, half
    ))));
    assert!(!keeps_half_with!(SpecificChannels::rgb(|_: Vec2<usize>| (
        0.5_f32, 0.5_f32, 0.5_f32
    ))));
    Ok(())
}
