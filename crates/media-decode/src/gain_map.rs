//! Gain map metadata, whatever the container: ISO 21496-1 (binary, or as `ImageIO` lists it in XMP), the XMP `hdrgm`
//! properties of Ultra HDR, and Apple's own gain map.
//!
//! `hdrgm` values are log2 like the standard's, so they map one to one. Apple's map is not an ISO curve: its gain is
//! `1 + (headroom - 1) * eotf(sample)`, with the sRGB EOTF (Apple, "Applying Apple HDR effect to your photos"). Its
//! samples are re-encoded here so that the ISO formula gives that gain at full weight, and everything downstream
//! sees one kind of map.

#![allow(
    clippy::suboptimal_flops,
    reason = "Apple's formulas keep their published form, so they can be checked against it"
)]

#[cfg(target_os = "macos")]
use atlas_color_core::primaries::Primaries;
use atlas_color_core::transfer::srgb_eotf;
#[cfg(target_os = "macos")]
use color_management::{Declaration, resolve};
#[cfg(target_os = "macos")]
use decoded_image::{GainMap, f16};
use decoded_image::{GainMapChannel, GainMapMetadata};

#[cfg(target_os = "macos")]
use crate::Limits;

/// ISO 21496-1 flags: three channels of metadata, gain applied in the base's colour space.
const MULTICHANNEL: u8 = 0x80;
const USE_BASE_COLOUR_SPACE: u8 = 0x40;
/// Pre-standard flags some writers set: numerators share one denominator; the map runs from HDR to SDR.
const COMMON_DENOMINATOR: u8 = 0x08;
const BACKWARD_DIRECTION: u8 = 0x04;

/// ISO 21496-1 binary metadata: what follows the URN of a JPEG segment, or the version byte of a `tmap` item.
pub fn iso_metadata(payload: &[u8]) -> Option<GainMapMetadata> {
    let mut reader = Reader(payload);
    if reader.u16()? != 0 {
        return None;
    }
    let _writer_version = reader.u16()?;
    let flags = reader.u8()?;
    if flags & BACKWARD_DIRECTION != 0 {
        return None;
    }
    let common = (flags & COMMON_DENOMINATOR != 0).then(|| reader.u32()).flatten();
    if flags & COMMON_DENOMINATOR != 0 && common.is_none() {
        return None;
    }
    let base_headroom = reader.unsigned(common)?;
    let alternate_headroom = reader.unsigned(common)?;
    let count = if flags & MULTICHANNEL != 0 { 3 } else { 1 };
    let mut channels = Vec::with_capacity(count);
    for _ in 0..count {
        let gain_min = reader.signed(common)?;
        let gain_max = reader.signed(common)?;
        let gamma = reader.unsigned(common)?;
        let base_offset = reader.signed(common)?;
        let alternate_offset = reader.signed(common)?;
        channels.push(GainMapChannel::new(gain_min, gain_max, gamma, base_offset, alternate_offset).ok()?);
    }
    GainMapMetadata::new(
        base_headroom,
        alternate_headroom,
        flags & USE_BASE_COLOUR_SPACE != 0,
        channels,
    )
    .ok()
}

/// Big-endian fields, consumed from the front.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, tail) = self.0.split_first_chunk::<N>()?;
        self.0 = tail;
        Some(*head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_be_bytes)
    }

    fn denominator(&mut self, common: Option<u32>) -> Option<f64> {
        let denominator = match common {
            Some(common) => common,
            None => self.u32()?,
        };
        (denominator != 0).then(|| f64::from(denominator))
    }

    fn unsigned(&mut self, common: Option<u32>) -> Option<f64> {
        let numerator = f64::from(self.u32()?);
        Some(numerator / self.denominator(common)?)
    }

    fn signed(&mut self, common: Option<u32>) -> Option<f64> {
        let numerator = f64::from(self.take().map(i32::from_be_bytes)?);
        Some(numerator / self.denominator(common)?)
    }
}

/// The values of an XMP property, as an attribute, an element, or an `rdf:Seq` of `rdf:li`.
fn xmp_values<'a>(xmp: &'a str, name: &str) -> Vec<&'a str> {
    let close = format!("</{name}>");
    let mut values = Vec::new();
    let mut rest = xmp;
    while let Some(found) = rest.find(name) {
        let closing = rest[..found].ends_with("</");
        let after = &rest[found + name.len()..];
        rest = after;
        if closing {
            continue;
        }
        if let Some(quoted) = after.strip_prefix("=\"") {
            if let Some(end) = quoted.find('"') {
                values.push(&quoted[..end]);
            }
        } else if let Some(element) = after.strip_prefix('>')
            && let Some(end) = element.find(&close)
        {
            let body = &element[..end];
            let items: Vec<&str> = body
                .split("<rdf:li")
                .skip(1)
                .filter_map(|item| {
                    let start = item.find('>')? + 1;
                    Some(&item[start..start + item[start..].find('<')?])
                })
                .collect();
            if items.is_empty() {
                values.push(body.trim());
            } else {
                values.extend(items);
            }
        }
    }
    values
}

fn xmp_numbers(xmp: &str, name: &str) -> Vec<f64> {
    xmp_values(xmp, name)
        .iter()
        .filter_map(|value| value.trim().parse().ok())
        .collect()
}

/// One value per channel, from a property that holds one or `count` values, with `default` when absent.
fn per_channel(xmp: &str, name: &str, count: usize, default: Option<f64>) -> Option<Vec<f64>> {
    let values = xmp_numbers(xmp, name);
    match values.len() {
        0 => Some(vec![default?; count]),
        1 => Some(vec![values[0]; count]),
        n if n == count => Some(values),
        _ => None,
    }
}

/// The `hdrgm` properties of an Ultra HDR gain map (Adobe gain map 1.0). `GainMapMax` and `HDRCapacityMax` are
/// required; the offsets default to 1/64, as the specification says. An HDR base (`BaseRenditionIsHDR`) is refused:
/// no file in the corpus shows that Adobe's convention for it matches the signed weight of ISO 21496-1.
pub fn hdrgm_metadata(xmp: &str) -> Option<GainMapMetadata> {
    if xmp_values(xmp, "hdrgm:BaseRenditionIsHDR")
        .first()
        .is_some_and(|value| value.eq_ignore_ascii_case("true"))
    {
        return None;
    }
    let count = xmp_numbers(xmp, "hdrgm:GainMapMax").len();
    let count = if count == 3 { 3 } else { 1 };
    let gain_min = per_channel(xmp, "hdrgm:GainMapMin", count, Some(0.0))?;
    let gain_max = per_channel(xmp, "hdrgm:GainMapMax", count, None)?;
    let gamma = per_channel(xmp, "hdrgm:Gamma", count, Some(1.0))?;
    let base_offset = per_channel(xmp, "hdrgm:OffsetSDR", count, Some(1.0 / 64.0))?;
    let alternate_offset = per_channel(xmp, "hdrgm:OffsetHDR", count, Some(1.0 / 64.0))?;
    let lower_capacity = xmp_numbers(xmp, "hdrgm:HDRCapacityMin")
        .first()
        .copied()
        .unwrap_or(0.0);
    let upper_capacity = *xmp_numbers(xmp, "hdrgm:HDRCapacityMax").first()?;
    let channels = (0..count)
        .map(|c| {
            GainMapChannel::new(
                gain_min[c],
                gain_max[c],
                gamma[c],
                base_offset[c],
                alternate_offset[c],
            )
            .ok()
        })
        .collect::<Option<Vec<_>>>()?;
    GainMapMetadata::new(lower_capacity, upper_capacity, true, channels).ok()
}

/// The ISO 21496-1 parameters as `ImageIO` lists them (`HDRToneMap`) for an HEIC gain map.
#[cfg(target_os = "macos")]
pub fn tone_map_metadata(xmp: &str) -> Option<GainMapMetadata> {
    let base = *xmp_numbers(xmp, "HDRToneMap:BaseHeadroom").first()?;
    let alternate = *xmp_numbers(xmp, "HDRToneMap:AlternateHeadroom").first()?;
    let use_base = xmp_values(xmp, "HDRToneMap:BaseColorIsWorkingColor")
        .first()
        .is_none_or(|value| !value.eq_ignore_ascii_case("false"));
    let gain_min = xmp_numbers(xmp, "HDRToneMap:GainMapMin");
    let gain_max = xmp_numbers(xmp, "HDRToneMap:GainMapMax");
    let gamma = xmp_numbers(xmp, "HDRToneMap:Gamma");
    let base_offset = xmp_numbers(xmp, "HDRToneMap:BaseOffset");
    let alternate_offset = xmp_numbers(xmp, "HDRToneMap:AlternateOffset");
    let count = gain_min.len();
    if [&gain_max, &gamma, &base_offset, &alternate_offset]
        .iter()
        .any(|values| values.len() != count)
    {
        return None;
    }
    let channels = (0..count)
        .map(|c| {
            GainMapChannel::new(
                gain_min[c],
                gain_max[c],
                gamma[c],
                base_offset[c],
                alternate_offset[c],
            )
            .ok()
        })
        .collect::<Option<Vec<_>>>()?;
    GainMapMetadata::new(base, alternate, use_base, channels).ok()
}

/// Whether an XMP packet marks an Apple gain map.
pub fn is_apple_gain_map(xmp: &str) -> bool {
    xmp.contains("urn:com:apple:photo:2020:aux:hdrgainmap") || xmp.contains("HDRGainMap:HDRGainMapVersion")
}

/// The linear headroom an Apple gain map states in XMP, from its second version on.
pub fn apple_xmp_headroom(xmp: &str) -> Option<f64> {
    xmp_numbers(xmp, "HDRGainMap:HDRGainMapHeadroom").first().copied()
}

/// The linear headroom of an earlier Apple gain map, from maker note tags 33 and 48 (Apple's published formula).
pub fn apple_maker_headroom(tag33: f64, tag48: f64) -> f64 {
    let stops = if tag33 < 1.0 {
        if tag48 <= 0.01 {
            -20.0 * tag48 + 1.8
        } else {
            -0.101 * tag48 + 1.601
        }
    } else if tag48 <= 0.01 {
        -70.0 * tag48 + 3.0
    } else {
        -0.303 * tag48 + 2.303
    };
    stops.max(0.0).exp2()
}

/// Metadata for an Apple map re-encoded by [`apple_encoded`]. `None` for a headroom that adds nothing.
pub fn apple_metadata(headroom: f64) -> Option<GainMapMetadata> {
    if !headroom.is_finite() || headroom <= 1.0 {
        return None;
    }
    let stops = headroom.log2();
    let channel = GainMapChannel::new(0.0, stops, 1.0, 0.0, 0.0).ok()?;
    GainMapMetadata::new(0.0, stops, true, vec![channel]).ok()
}

/// Re-encodes one Apple sample for the ISO formula: `2^(log2(headroom) * encoded)` equals Apple's gain.
pub fn apple_encoded(sample: f64, headroom: f64) -> f64 {
    let gain = 1.0 + (headroom - 1.0) * srgb_eotf(sample.clamp(0.0, 1.0));
    gain.log(headroom).clamp(0.0, 1.0)
}

/// The gain map `ImageIO` found for the primary image. `base` holds the base rendition's primaries.
#[cfg(target_os = "macos")]
pub fn from_image_io(bytes: &[u8], base: Primaries, limits: Limits) -> Option<GainMap> {
    use atlas_platform_image_codec::{AppleGainMapKind, apple_gain_map};
    /// The `L008` Core Video format: 8-bit grey.
    const L008: u32 = 0x4c30_3038;
    let map = apple_gain_map(bytes, limits.max_pixels)?;
    if map.pixel_format != L008 {
        return None;
    }
    let xmp = String::from_utf8_lossy(&map.xmp);
    let apple_headroom = match map.kind {
        AppleGainMapKind::Iso => None,
        AppleGainMapKind::Apple => Some(apple_xmp_headroom(&xmp).or_else(|| {
            map.maker_note
                .map(|(tag33, tag48)| apple_maker_headroom(tag33, tag48))
        })?),
    };
    let metadata = match apple_headroom {
        Some(headroom) => apple_metadata(headroom)?,
        None => tone_map_metadata(&xmp)?,
    };
    let (width, height) = (map.width as usize, map.height as usize);
    if map.bytes_per_row < width || map.data.len() < map.bytes_per_row * height {
        return None;
    }
    let samples: Vec<f16> = map
        .data
        .chunks_exact(map.bytes_per_row)
        .take(height)
        .flat_map(|row| &row[..width])
        .map(|&value| {
            let sample = f64::from(value) / 255.0;
            f16::from_f64(apple_headroom.map_or(sample, |headroom| apple_encoded(sample, headroom)))
        })
        .collect();
    let primaries = if metadata.use_base_color_space() {
        base
    } else {
        map.alternate_icc
            .as_deref()
            .and_then(|profile| resolve(Declaration::Icc(profile)).primaries())
            .unwrap_or(base)
    };
    GainMap::new(map.width, map.height, 1, samples, metadata, primaries).ok()
}

#[cfg(test)]
mod tests;
