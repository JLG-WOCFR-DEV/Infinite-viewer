//! The ISO 21496-1 gain map of an AVIF file: a `tmap` derived item whose `dimg` inputs are the base image and the
//! gain map, with the alternate rendition's `colr` on the `tmap` item.
//!
//! `avif-rust` parses the `tmap` metadata but keeps the gain map's AV1 data private, and only hands it to its own
//! decoder. The boxes that locate that data are read here, so that libdav1d decodes every AV1 picture (decision D10).

use atlas_color_core::primaries::Primaries;
use color_management::{Declaration, resolve};
use decoded_image::{GainMap, GainMapChannel, GainMapMetadata, f16};

use super::{ItemKind, Siting, decode_item};
use crate::Limits;

/// The monochrome bit of the third `av1C` byte.
const AV1C_MONOCHROME: u8 = 0x10;

/// The gain map of an AVIF file, when it has one that can be read. `base` holds the base rendition's primaries.
pub fn gain_map(bytes: &[u8], base: Primaries, limits: Limits) -> Option<GainMap> {
    let parsed = avif_rust::parse_gain_map_metadata(bytes).ok()??;
    let metadata = metadata(&parsed)?;
    let items = Items::read(bytes)?;
    let tone_map = items.first_of_type(*b"tmap")?;
    let (from, inputs) = items.derivations.iter().find(|(from, _)| *from == tone_map)?;
    let (_, &[_, map_item]) = (from, inputs.as_slice()) else {
        return None;
    };
    if items.types.iter().find(|(id, _)| *id == map_item)?.1 != *b"av01" {
        return None;
    }
    let payload = items.payload(bytes, map_item)?;
    let configuration = items.property(map_item, *b"av1C");
    let signalling = items
        .property(map_item, *b"colr")
        .and_then(Colour::read)
        .and_then(|colour| match colour {
            Colour::Nclx {
                matrix, full_range, ..
            } => Some((matrix, full_range)),
            Colour::Icc(_) => None,
        });
    let item = decode_item(
        None,
        &payload,
        ItemKind::Colour {
            siting: Siting::from_av1_config(configuration),
            signalling,
        },
        limits,
    )
    .ok()?;
    let monochrome = configuration
        .and_then(|config| config.get(2))
        .is_some_and(|flags| flags & AV1C_MONOCHROME != 0);
    let channels: u8 = if monochrome { 1 } else { 3 };
    let samples: Vec<f16> = item
        .samples
        .iter()
        .step_by(if monochrome { 3 } else { 1 })
        .map(|&value| f16::from_f32(f32::from(value) / f32::from(u16::MAX)))
        .collect();
    let primaries = if metadata.use_base_color_space() {
        base
    } else {
        items
            .property(tone_map, *b"colr")
            .and_then(Colour::read)
            .and_then(|colour| colour.primaries())
            .unwrap_or(base)
    };
    GainMap::new(
        u32::try_from(item.width).ok()?,
        u32::try_from(item.height).ok()?,
        channels,
        samples,
        metadata,
        primaries,
    )
    .ok()
}

fn metadata(parsed: &avif_rust::GainMapMetadata) -> Option<GainMapMetadata> {
    #[allow(
        clippy::cast_precision_loss,
        reason = "rationals of 32-bit terms, which f64 holds exactly"
    )]
    let value = |rational: avif_rust::GainMapRational| {
        (rational.denominator != 0).then(|| rational.numerator as f64 / f64::from(rational.denominator))
    };
    let channels = parsed
        .channels
        .iter()
        .map(|channel| {
            GainMapChannel::new(
                value(channel.gain_map_min)?,
                value(channel.gain_map_max)?,
                value(channel.gamma)?,
                value(channel.base_offset)?,
                value(channel.alternate_offset)?,
            )
            .ok()
        })
        .collect::<Option<Vec<_>>>()?;
    GainMapMetadata::new(
        value(parsed.base_hdr_headroom)?,
        value(parsed.alternate_hdr_headroom)?,
        parsed.use_base_colour_space,
        channels,
    )
    .ok()
}

/// A `colr` box.
enum Colour<'a> {
    Nclx {
        primaries: u8,
        transfer: u8,
        matrix: u8,
        full_range: bool,
    },
    Icc(&'a [u8]),
}

impl<'a> Colour<'a> {
    fn read(body: &'a [u8]) -> Option<Self> {
        let (kind, data) = body.split_first_chunk::<4>()?;
        match kind {
            b"nclx" => {
                let field = |at: usize| u8::try_from(u16_at(data, at)?).ok();
                Some(Self::Nclx {
                    primaries: field(0)?,
                    transfer: field(2)?,
                    matrix: field(4)?,
                    full_range: data.get(6)? & 0x80 != 0,
                })
            }
            b"rICC" | b"prof" => Some(Self::Icc(data)),
            _ => None,
        }
    }

    fn primaries(&self) -> Option<Primaries> {
        match *self {
            Self::Nclx {
                primaries,
                transfer,
                matrix,
                full_range,
            } => resolve(Declaration::Cicp {
                primaries,
                transfer,
                matrix,
                full_range,
            })
            .primaries(),
            Self::Icc(profile) => resolve(Declaration::Icc(profile)).primaries(),
        }
    }
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

/// A big-endian integer of `size` bytes (0, 4 or 8, or 2 for `iloc` lengths).
fn number_at(data: &[u8], at: usize, size: usize) -> Option<usize> {
    if size > 8 {
        return None;
    }
    let bytes = data.get(at..at + size)?;
    usize::try_from(
        bytes
            .iter()
            .fold(0_u64, |value, &byte| (value << 8) | u64::from(byte)),
    )
    .ok()
}

/// The ISO BMFF boxes in `data`: type and body. A size of 0 runs to the end of `data`.
fn boxes(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let size = usize::try_from(u32_at(rest, 0)?).ok()?;
        let kind = rest.get(4..8)?;
        let (header, size) = match size {
            0 => (8, rest.len()),
            1 => (
                16,
                usize::try_from(u64::from_be_bytes(*rest.get(8..)?.first_chunk()?)).ok()?,
            ),
            size => (8, size),
        };
        let body = rest.get(header..size)?;
        rest = &rest[size..];
        Some((kind, body))
    })
}

/// One `iloc` extent: an offset, from the file or from `idat`, and a length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Extent {
    in_idat: bool,
    offset: usize,
    length: usize,
}

/// What the `meta` box says about its items.
#[derive(Debug, Default, PartialEq, Eq)]
struct Items<'a> {
    types: Vec<(u32, [u8; 4])>,
    /// `dimg` references: the derived item and its inputs.
    derivations: Vec<(u32, Vec<u32>)>,
    locations: Vec<(u32, Vec<Extent>)>,
    /// `ipco`, in order: property index n is element n - 1.
    properties: Vec<(&'a [u8], &'a [u8])>,
    /// `ipma`: an item and its property indices.
    associations: Vec<(u32, Vec<u16>)>,
    idat: &'a [u8],
}

impl<'a> Items<'a> {
    fn read(file: &'a [u8]) -> Option<Self> {
        let (_, meta) = boxes(file).find(|(kind, _)| *kind == b"meta")?;
        let mut items = Self::default();
        for (kind, body) in boxes(meta.get(4..)?) {
            match kind {
                b"iinf" => items.read_iinf(body)?,
                b"iref" => items.read_iref(body)?,
                b"iloc" => items.read_iloc(body)?,
                b"iprp" => items.read_iprp(body)?,
                b"idat" => items.idat = body,
                _ => {}
            }
        }
        Some(items)
    }

    fn read_iinf(&mut self, body: &'a [u8]) -> Option<()> {
        let entries = if *body.first()? == 0 { 6 } else { 8 };
        for (kind, entry) in boxes(body.get(entries..)?) {
            if kind == b"infe" {
                let version = *entry.first()?;
                let (id, kind_at) = match version {
                    2 => (u32::from(u16_at(entry, 4)?), 8),
                    3 => (u32_at(entry, 4)?, 10),
                    _ => continue,
                };
                self.types.push((id, *entry.get(kind_at..)?.first_chunk()?));
            }
        }
        Some(())
    }

    fn read_iref(&mut self, body: &'a [u8]) -> Option<()> {
        let wide = *body.first()? != 0;
        let id = |data: &[u8], at: usize| {
            if wide {
                u32_at(data, at)
            } else {
                u16_at(data, at).map(u32::from)
            }
        };
        let width = if wide { 4 } else { 2 };
        for (kind, reference) in boxes(body.get(4..)?) {
            if kind == b"dimg" {
                let from = id(reference, 0)?;
                let count = usize::from(u16_at(reference, width)?);
                let inputs = (0..count)
                    .map(|index| id(reference, width + 2 + index * width))
                    .collect::<Option<Vec<_>>>()?;
                self.derivations.push((from, inputs));
            }
        }
        Some(())
    }

    fn read_iloc(&mut self, body: &[u8]) -> Option<()> {
        let version = *body.first()?;
        let sizes = *body.get(4)?;
        let (offset_size, length_size) = (usize::from(sizes >> 4), usize::from(sizes & 0xf));
        let sizes = *body.get(5)?;
        let base_size = usize::from(sizes >> 4);
        let index_size = if version == 0 { 0 } else { usize::from(sizes & 0xf) };
        let (count, mut at) = if version < 2 {
            (u32::from(u16_at(body, 6)?), 8)
        } else {
            (u32_at(body, 6)?, 10)
        };
        for _ in 0..count {
            let (id, after) = if version < 2 {
                (u32::from(u16_at(body, at)?), at + 2)
            } else {
                (u32_at(body, at)?, at + 4)
            };
            at = after;
            let mut in_idat = false;
            if version != 0 {
                in_idat = u16_at(body, at)? & 0xf == 1;
                at += 2;
            }
            at += 2; // data_reference_index
            let base = number_at(body, at, base_size)?;
            at += base_size;
            let extents = u16_at(body, at)?;
            at += 2;
            let mut location = Vec::with_capacity(usize::from(extents));
            for _ in 0..extents {
                at += index_size;
                let offset = base.checked_add(number_at(body, at, offset_size)?)?;
                at += offset_size;
                let length = number_at(body, at, length_size)?;
                at += length_size;
                location.push(Extent {
                    in_idat,
                    offset,
                    length,
                });
            }
            self.locations.push((id, location));
        }
        Some(())
    }

    fn read_iprp(&mut self, body: &'a [u8]) -> Option<()> {
        for (kind, inner) in boxes(body) {
            match kind {
                b"ipco" => self.properties.extend(boxes(inner)),
                b"ipma" => self.read_ipma(inner)?,
                _ => {}
            }
        }
        Some(())
    }

    fn read_ipma(&mut self, body: &[u8]) -> Option<()> {
        let version = *body.first()?;
        let wide_index = body.get(3)? & 1 != 0;
        let count = u32_at(body, 4)?;
        let mut at = 8;
        for _ in 0..count {
            let id = if version == 0 {
                at += 2;
                u32::from(u16_at(body, at - 2)?)
            } else {
                at += 4;
                u32_at(body, at - 4)?
            };
            let associations = *body.get(at)?;
            at += 1;
            let mut indices = Vec::with_capacity(usize::from(associations));
            for _ in 0..associations {
                indices.push(if wide_index {
                    at += 2;
                    u16_at(body, at - 2)? & 0x7fff
                } else {
                    at += 1;
                    u16::from(*body.get(at - 1)? & 0x7f)
                });
            }
            self.associations.push((id, indices));
        }
        Some(())
    }

    fn first_of_type(&self, kind: [u8; 4]) -> Option<u32> {
        self.types
            .iter()
            .find(|(_, found)| *found == kind)
            .map(|(id, _)| *id)
    }

    /// The body of an item's first property of type `kind`. An `av1C` or `colr` body starts at its first field.
    fn property(&self, item: u32, kind: [u8; 4]) -> Option<&'a [u8]> {
        let (_, indices) = self.associations.iter().find(|(id, _)| *id == item)?;
        indices.iter().find_map(|&index| {
            let (found, body) = self.properties.get(usize::from(index).checked_sub(1)?)?;
            (*found == kind.as_slice()).then_some(*body)
        })
    }

    /// An item's bytes, its extents joined.
    fn payload(&self, file: &[u8], item: u32) -> Option<Vec<u8>> {
        let (_, extents) = self.locations.iter().find(|(id, _)| *id == item)?;
        let mut payload = Vec::new();
        for extent in extents {
            let source = if extent.in_idat { self.idat } else { file };
            payload.extend_from_slice(source.get(extent.offset..extent.offset.checked_add(extent.length)?)?);
        }
        Some(payload)
    }
}

#[cfg(test)]
mod tests;
