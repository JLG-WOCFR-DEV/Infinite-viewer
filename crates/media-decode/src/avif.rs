//! AVIF: the container through `avif-rust` 0.1.2, the AV1 data through libdav1d (decision D10).
//!
//! `avif-rust` reads items, grids, the `colr` boxes, alpha and the transformative properties. Its own AV1 decoder
//! is not used: it refuses AV1 frames split into several tiles, which libaom writes for large images. Each AV1
//! picture is converted to full-range RGB16 here, with chroma upsampled bilinearly at the position the `av1C`
//! record declares, so 10- and 12-bit sources keep their precision.

use std::ops::Range;

use atlas_color_core::primaries::Primaries;
use color_management::{Declaration, FormatDefault, resolve};
use decoded_image::SourceEncoding;
use image::metadata::Orientation;

use crate::raster::{Raster, Samples, Source};
use crate::{DecodeError, Limits};

mod tone_map;

/// The primary item of an AVIF file, with its alpha item when there is one.
/// The size of the image a parsed AVIF shows: its grid's output, or its primary item's `ispe`.
fn shown_size(info: &avif_rust::AvifInfo) -> Result<(u32, u32), DecodeError> {
    match &info.primary_grid {
        Some(grid) => Ok((grid.output_width, grid.output_height)),
        None => Ok((
            info.width.ok_or(DecodeError::Layout("AVIF without ispe"))?,
            info.height.ok_or(DecodeError::Layout("AVIF without ispe"))?,
        )),
    }
}

/// The size of the image in an AVIF, from its container alone.
pub fn dimensions(bytes: &[u8]) -> Result<(u32, u32), DecodeError> {
    let rich = avif_rust::parse_rich_info(bytes).map_err(|e| DecodeError::Avif(e.to_string()))?;
    shown_size(&rich.info)
}

pub fn avif(bytes: &[u8], limits: Limits) -> Result<(Raster, Source), DecodeError> {
    let rich = avif_rust::parse_rich_info(bytes).map_err(|e| DecodeError::Avif(e.to_string()))?;
    let info = &rich.info;
    let (width, height) = shown_size(info)?;
    limits.check(width, height)?;
    let nclx = rich.color_information.nclx;
    let config = info
        .av1_config
        .as_deref()
        .or_else(|| info.primary_grid.as_ref()?.cells.first()?.av1_config.as_deref());
    let signalling = nclx.map(|n| {
        (
            u8::try_from(n.matrix_coefficients).unwrap_or(2),
            n.full_range_flag,
        )
    });
    let colour = decode_item(
        info.primary_grid.as_ref(),
        &info.primary_item_payload,
        ItemKind::Colour {
            siting: Siting::from_av1_config(config),
            signalling,
        },
        limits,
    )?;
    let alpha = match (&info.alpha_grid, info.alpha_auxiliary_items.first()) {
        (Some(grid), _) => Some(decode_item(Some(grid), &[], ItemKind::Alpha, limits)?),
        (None, Some(item)) => Some(decode_item(None, &item.payload, ItemKind::Alpha, limits)?),
        (None, None) => None,
    };
    let (width, height) = (colour.width, colour.height);
    let mut channels = 3;
    let mut samples = colour.samples;
    if let Some(alpha) = alpha {
        if (alpha.width, alpha.height) != (width, height) {
            return Err(DecodeError::Avif(
                "the alpha item does not match the colour item".to_owned(),
            ));
        }
        samples = interleave_alpha(&samples, &alpha.samples, info.alpha_premultiplied);
        channels = 4;
    }
    let (samples, width, height) = match info
        .clean_aperture
        .as_ref()
        .and_then(|c| crop_rect(c, width, height))
    {
        Some(rect) => (crop(&samples, width, channels, &rect), rect.width, rect.height),
        None => (samples, width, height),
    };
    let raster = Raster::new(
        u32::try_from(width).map_err(|_| DecodeError::Layout("AVIF width"))?,
        u32::try_from(height).map_err(|_| DecodeError::Layout("AVIF height"))?,
        channels,
        Samples::U16(samples),
    )?;
    let [primaries, transfer, _] = colour.bitstream;
    let declaration = match (&rich.color_information.icc_profile, nclx) {
        (Some(profile), _) => Declaration::Icc(profile),
        (None, Some(n)) => Declaration::Cicp {
            primaries: u8::try_from(n.color_primaries).unwrap_or(2),
            transfer: u8::try_from(n.transfer_characteristics).unwrap_or(2),
            matrix: 0,
            full_range: true,
        },
        // Nothing declared: MIAF readers assume sRGB, as libavif does.
        (None, None) if primaries == 2 && transfer == 2 => Declaration::Absent(FormatDefault::Srgb),
        (None, None) => Declaration::Cicp {
            primaries,
            transfer,
            matrix: 0,
            full_range: true,
        },
    };
    let resolved = resolve(declaration);
    let encoding = SourceEncoding::new("avif", colour.bits, false, resolved.signal(), colour.content_peak)?;
    let orientation = orientation(info.rotation.map(|r| r.angle), info.mirror.map(|m| m.axis));
    // A crop would have to apply to the map too, in its own scale: no writer does this, so the map is left out.
    let gain_map = info
        .clean_aperture
        .is_none()
        .then(|| tone_map::gain_map(bytes, resolved.primaries().unwrap_or(Primaries::Rec2020), limits))
        .flatten();
    Ok((
        raster,
        Source {
            encoding,
            resolved,
            orientation,
            gain_map,
        },
    ))
}

/// One decoded item (a picture or a grid of pictures) as interleaved 16-bit samples: RGB for colour, one channel
/// for alpha.
struct Item {
    width: usize,
    height: usize,
    bits: u8,
    samples: Vec<u16>,
    /// Primaries, transfer and matrix from the AV1 sequence header.
    bitstream: [u8; 3],
    /// `MaxCLL` in cd/m², when the bitstream carries it.
    content_peak: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
enum ItemKind {
    /// Converted to RGB. `signalling` (matrix and full range from the `colr` nclx box) takes precedence over the
    /// sequence header, as MIAF specifies.
    Colour {
        siting: Siting,
        signalling: Option<(u8, bool)>,
    },
    /// Its luma plane only.
    Alpha,
}

impl ItemKind {
    const fn channels(self) -> usize {
        match self {
            Self::Colour { .. } => 3,
            Self::Alpha => 1,
        }
    }
}

/// Decodes a single picture, or the cells of a grid in parallel into the grid's canvas.
fn decode_item(
    grid: Option<&avif_rust::GridImage>,
    payload: &[u8],
    kind: ItemKind,
    limits: Limits,
) -> Result<Item, DecodeError> {
    let Some(grid) = grid else {
        let picture = decode_picture(payload.to_vec(), 0, limits)?;
        let (width, height) = (picture.width() as usize, picture.height() as usize);
        let mut samples = vec![0; width * height * kind.channels()];
        let rows = height.div_ceil(workers(width * height));
        let results: Vec<Result<(), DecodeError>> = std::thread::scope(|scope| {
            let handles: Vec<_> = samples
                .chunks_mut(rows * width * kind.channels())
                .enumerate()
                .map(|(band, out)| {
                    let picture = &picture;
                    scope.spawn(move || {
                        convert(
                            picture,
                            kind,
                            band * rows..(band + 1) * rows,
                            0..width,
                            out,
                            width,
                        )
                    })
                })
                .collect();
            join_all(handles)
        });
        results.into_iter().collect::<Result<(), _>>()?;
        return Ok(Item {
            width,
            height,
            bits: bits(&picture)?,
            samples,
            bitstream: bitstream(&picture),
            content_peak: content_peak(&picture),
        });
    };
    let (width, height) = (grid.output_width as usize, grid.output_height as usize);
    let columns = usize::from(grid.columns.max(1));
    if grid.cells.len() != columns * usize::from(grid.rows) || grid.cells.is_empty() {
        return Err(DecodeError::Avif(
            "the grid's cells do not fill its rows and columns".to_owned(),
        ));
    }
    let channels = kind.channels();
    let cells: Vec<Result<Picture, DecodeError>> = std::thread::scope(|scope| {
        let per_worker = grid.cells.len().div_ceil(workers(width * height));
        #[allow(
            clippy::needless_collect,
            reason = "every worker must be spawned before the first is joined"
        )]
        let handles: Vec<_> = grid
            .cells
            .chunks(per_worker)
            .map(|cells| {
                scope.spawn(move || {
                    cells
                        .iter()
                        .map(|cell| decode_picture(cell.payload.clone(), 1, limits))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| vec![Err(DecodeError::Layout("an AV1 decoding thread panicked"))])
            })
            .collect()
    });
    let cells = cells.into_iter().collect::<Result<Vec<_>, _>>()?;
    let (cell_width, cell_height) = cells
        .first()
        .map(|p| (p.width() as usize, p.height() as usize))
        .ok_or(DecodeError::Layout("empty grid"))?;
    if cells
        .iter()
        .any(|p| (p.width() as usize, p.height() as usize) != (cell_width, cell_height))
        || cell_width * columns < width
        || cell_height * usize::from(grid.rows) < height
    {
        return Err(DecodeError::Avif(
            "the grid's cells do not cover its canvas".to_owned(),
        ));
    }
    let mut samples = vec![0; width * height * channels];
    // Each band of the canvas is one row of cells, so the cells of a row convert in parallel with the others.
    let results: Vec<Result<(), DecodeError>> = std::thread::scope(|scope| {
        let handles: Vec<_> = samples
            .chunks_mut(cell_height * width * channels)
            .enumerate()
            .map(|(row, band)| {
                let cells = &cells;
                scope.spawn(move || {
                    let band_height = band.len() / (width * channels);
                    for column in 0..columns {
                        let picture = &cells[row * columns + column];
                        let x0 = column * cell_width;
                        let span = cell_width.min(width.saturating_sub(x0));
                        if span == 0 {
                            continue;
                        }
                        let mut cell = vec![0; band_height * span * channels];
                        convert(picture, kind, 0..band_height, 0..span, &mut cell, span)?;
                        for y in 0..band_height {
                            let to = (y * width + x0) * channels;
                            band[to..to + span * channels]
                                .copy_from_slice(&cell[y * span * channels..(y + 1) * span * channels]);
                        }
                    }
                    Ok(())
                })
            })
            .collect();
        join_all(handles)
    });
    results.into_iter().collect::<Result<(), _>>()?;
    let first = &cells[0];
    Ok(Item {
        width,
        height,
        bits: bits(first)?,
        samples,
        bitstream: bitstream(first),
        content_peak: content_peak(first),
    })
}

type Picture = dav1d::Picture;

fn join_all<T>(
    handles: Vec<std::thread::ScopedJoinHandle<'_, Result<T, DecodeError>>>,
) -> Vec<Result<T, DecodeError>> {
    handles
        .into_iter()
        .map(|handle| {
            handle
                .join()
                .unwrap_or(Err(DecodeError::Layout("a conversion thread panicked")))
        })
        .collect()
}

/// At most this many threads per decode, whatever the core count.
const MAX_WORKERS: usize = 16;
/// Pictures below this many pixels convert on the calling thread.
const PARALLEL_MIN_PIXELS: usize = 1 << 18;

fn workers(pixels: usize) -> usize {
    if pixels < PARALLEL_MIN_PIXELS {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_WORKERS))
}

/// Decodes one AV1 payload with libdav1d. `threads` 0 lets libdav1d choose, which tiles of one frame use.
fn decode_picture(payload: Vec<u8>, threads: u32, limits: Limits) -> Result<Picture, DecodeError> {
    let dav1d_error = |e: dav1d::Error| DecodeError::Avif(format!("libdav1d: {e}"));
    let mut settings = dav1d::Settings::new();
    settings.set_n_threads(threads);
    settings.set_max_frame_delay(1);
    settings.set_frame_size_limit(u32::try_from(limits.max_pixels).unwrap_or(u32::MAX));
    let mut decoder = dav1d::Decoder::with_settings(&settings).map_err(dav1d_error)?;
    match decoder.send_data(payload, None, None, None) {
        Ok(()) | Err(dav1d::Error::Again) => {}
        Err(error) => return Err(dav1d_error(error)),
    }
    // One still picture: libdav1d either returns it, or asks for the pending data to be sent again.
    for _ in 0..64 {
        match decoder.get_picture() {
            Ok(picture) => return Ok(picture),
            Err(dav1d::Error::Again) => match decoder.send_pending_data() {
                Ok(()) | Err(dav1d::Error::Again) => {}
                Err(error) => return Err(dav1d_error(error)),
            },
            Err(error) => return Err(dav1d_error(error)),
        }
    }
    Err(DecodeError::Avif("libdav1d returned no picture".to_owned()))
}

fn bits(picture: &Picture) -> Result<u8, DecodeError> {
    u8::try_from(picture.bit_depth()).map_err(|_| DecodeError::Layout("AV1 bit depth"))
}

fn bitstream(picture: &Picture) -> [u8; 3] {
    [
        picture.color_primaries() as u8,
        picture.transfer_characteristic() as u8,
        picture.matrix_coefficients() as u8,
    ]
}

fn content_peak(picture: &Picture) -> Option<f32> {
    picture
        .content_light()
        .map(|level| f32::from(level.max_content_light_level))
        .filter(|nits| *nits > 0.0)
}

/// Where chroma samples sit relative to luma, from `chroma_sample_position` in the `av1C` record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Siting {
    /// Unknown: centred between luma samples on both axes, as libavif and libdav1d assume.
    Centre,
    /// `CSP_VERTICAL`: co-sited with the left luma column, centred vertically.
    Left,
    /// `CSP_COLOCATED`: co-sited with the top-left luma sample.
    TopLeft,
}

impl Siting {
    fn from_av1_config(config: Option<&[u8]>) -> Self {
        match config.and_then(|c| c.get(2)).map(|byte| byte & 0x03) {
            Some(1) => Self::Left,
            Some(2) => Self::TopLeft,
            _ => Self::Centre,
        }
    }

    const fn cosited(self) -> (bool, bool) {
        match self {
            Self::Centre => (false, false),
            Self::Left => (true, false),
            Self::TopLeft => (true, true),
        }
    }
}

/// Bilinear taps from a luma coordinate to two chroma samples: `c[first] * (1 - weight) + c[second] * weight`.
#[derive(Debug, Clone, Copy)]
struct Tap {
    first: usize,
    second: usize,
    weight: f32,
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "plane coordinates are far below 2^24 and the floor is taken of a non-negative value"
)]
fn taps(range: Range<usize>, shift: usize, cosited: bool, chroma_len: usize) -> Vec<Tap> {
    let last = chroma_len.saturating_sub(1);
    range
        .map(|luma| {
            if shift == 0 {
                let at = luma.min(last);
                return Tap {
                    first: at,
                    second: at,
                    weight: 0.0,
                };
            }
            let position = if cosited {
                luma as f32 / 2.0
            } else {
                f32::midpoint(luma as f32, 0.5) - 0.5
            };
            if position <= 0.0 {
                return Tap {
                    first: 0,
                    second: 0,
                    weight: 0.0,
                };
            }
            let first = (position.floor() as usize).min(last);
            Tap {
                first,
                second: (first + 1).min(last),
                weight: position - position.floor(),
            }
        })
        .collect()
}

/// Kr and Kb of a YCbCr matrix (H.273 table 4). Unspecified reads as BT.601, as libavif does.
const fn luma_weights(matrix: u8) -> Option<(f32, f32)> {
    match matrix {
        1 => Some((0.2126, 0.0722)),
        4 => Some((0.30, 0.11)),
        5 | 6 | 2 => Some((0.299, 0.114)),
        7 => Some((0.212, 0.087)),
        9 | 10 => Some((0.2627, 0.0593)),
        _ => None,
    }
}

/// Converts rows `rows` and columns `columns` of `picture` into `out` (row stride `out_width` samples per
/// channel): full-range RGB16 for colour, the luma plane for alpha.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "values are clamped to [0, 65535] before the conversion"
)]
fn convert(
    picture: &Picture,
    kind: ItemKind,
    rows: Range<usize>,
    columns: Range<usize>,
    out: &mut [u16],
    out_width: usize,
) -> Result<(), DecodeError> {
    use dav1d::PlanarImageComponent as Component;

    let height = picture.height() as usize;
    let rows = rows.start..rows.end.min(height);
    let bits = bits(picture)?;
    let wide = bits > 8;
    let sample = |data: &[u8], stride: usize, x: usize, y: usize| -> f32 {
        if wide {
            let at = y * stride + x * 2;
            f32::from(u16::from_le_bytes([data[at], data[at + 1]]))
        } else {
            f32::from(data[y * stride + x])
        }
    };
    let max = f32::from(u16::try_from((1_u32 << bits) - 1).unwrap_or(u16::MAX));
    let scale = f32::from(u16::try_from(1_u32 << bits.saturating_sub(8)).unwrap_or(1));
    let bitstream_full = picture.color_range() == dav1d::pixel::YUVRange::Full;
    let luma = picture.plane(Component::Y);
    let luma_stride = picture.stride(Component::Y) as usize;
    let to_u16 = |v: f32| (v.clamp(0.0, 1.0) * 65_535.0).round() as u16;
    let ItemKind::Colour { siting, signalling } = kind else {
        for (y, out_row) in rows.zip(out.chunks_exact_mut(out_width)) {
            for (x, value) in columns.clone().zip(out_row.iter_mut()) {
                let v = sample(&luma, luma_stride, x, y);
                *value = to_u16(if bitstream_full {
                    v / max
                } else {
                    16.0f32.mul_add(-scale, v) / (219.0 * scale)
                });
            }
        }
        return Ok(());
    };
    let (matrix, full) = signalling.unwrap_or_else(|| (picture.matrix_coefficients() as u8, bitstream_full));
    let (luma_offset, luma_range, chroma_range) = if full {
        (0.0, max, max)
    } else {
        (16.0 * scale, 219.0 * scale, 224.0 * scale)
    };
    let chroma_offset = 128.0 * scale;
    let first_column = columns.start;
    let layout = picture.pixel_layout();
    if layout == dav1d::PixelLayout::I400 {
        for (y, out_row) in rows.zip(out.chunks_exact_mut(out_width * 3)) {
            for (x, pixel) in
                (first_column..).zip(out_row.as_chunks_mut::<3>().0.iter_mut().take(columns.len()))
            {
                pixel.fill(to_u16(
                    (sample(&luma, luma_stride, x, y) - luma_offset) / luma_range,
                ));
            }
        }
        return Ok(());
    }
    let (sx, sy) = match layout {
        dav1d::PixelLayout::I420 => (1, 1),
        dav1d::PixelLayout::I422 => (1, 0),
        dav1d::PixelLayout::I444 | dav1d::PixelLayout::I400 => (0, 0),
    };
    let weights = if matrix == 0 {
        if (sx, sy) != (0, 0) {
            return Err(DecodeError::Avif(
                "identity matrix with subsampled chroma".to_owned(),
            ));
        }
        None
    } else {
        Some(luma_weights(matrix).ok_or_else(|| DecodeError::Avif(format!("matrix coefficients {matrix}")))?)
    };
    let width = picture.width() as usize;
    let (chroma_width, chroma_height) = ((width + sx) >> sx, (height + sy) >> sy);
    let (cosited_x, cosited_y) = siting.cosited();
    let column_taps = taps(columns, sx, cosited_x, chroma_width);
    let row_taps = taps(rows.clone(), sy, cosited_y, chroma_height);
    let (blue, red) = (picture.plane(Component::U), picture.plane(Component::V));
    let chroma_stride = picture.stride(Component::U) as usize;
    let chroma = |plane: &[u8], row: Tap, column: Tap| -> f32 {
        let top = sample(plane, chroma_stride, column.first, row.first).mul_add(
            1.0 - column.weight,
            sample(plane, chroma_stride, column.second, row.first) * column.weight,
        );
        let bottom = sample(plane, chroma_stride, column.first, row.second).mul_add(
            1.0 - column.weight,
            sample(plane, chroma_stride, column.second, row.second) * column.weight,
        );
        top.mul_add(1.0 - row.weight, bottom * row.weight)
    };
    for ((y, row), out_row) in rows.zip(&row_taps).zip(out.chunks_exact_mut(out_width * 3)) {
        for ((x, column), pixel) in (first_column..)
            .zip(&column_taps)
            .zip(out_row.as_chunks_mut::<3>().0.iter_mut())
        {
            let l = (sample(&luma, luma_stride, x, y) - luma_offset) / luma_range;
            let rgb = match weights {
                // Identity (4:4:4 only): the planes hold G, B and R, all scaled like luma.
                None => [
                    (sample(&red, chroma_stride, x, y) - luma_offset) / luma_range,
                    l,
                    (sample(&blue, chroma_stride, x, y) - luma_offset) / luma_range,
                ],
                Some((kr, kb)) => {
                    let cb = (chroma(&blue, *row, *column) - chroma_offset) / chroma_range;
                    let cr = (chroma(&red, *row, *column) - chroma_offset) / chroma_range;
                    let r = (2.0 * (1.0 - kr)).mul_add(cr, l);
                    let b = (2.0 * (1.0 - kb)).mul_add(cb, l);
                    [r, kb.mul_add(-b, kr.mul_add(-r, l)) / (1.0 - kr - kb), b]
                }
            };
            for (value, channel) in pixel.iter_mut().zip(rgb) {
                *value = to_u16(channel);
            }
        }
    }
    Ok(())
}

/// Appends alpha to RGB16, dividing colour by alpha first when the file stores it premultiplied (`prem`).
fn interleave_alpha(rgb: &[u16], alpha: &[u16], premultiplied: bool) -> Vec<u16> {
    let mut out = Vec::with_capacity(alpha.len() * 4);
    for (colour, &a) in rgb.as_chunks::<3>().0.iter().zip(alpha) {
        if premultiplied && a > 0 {
            out.extend(colour.iter().map(|&c| {
                u16::try_from((u32::from(c) * 65_535 + u32::from(a) / 2) / u32::from(a)).unwrap_or(u16::MAX)
            }));
        } else {
            out.extend_from_slice(colour);
        }
        out.push(a);
    }
    out
}

/// A crop inside the decoded picture, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

/// The rectangle a `clap` box selects (ISO/IEC 23008-12 6.5.9), or `None` when it is invalid or covers the whole
/// picture: its size and centre offset are fractions, and the crop must land on whole pixels.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the values are checked to be whole, non-negative and within the picture"
)]
fn crop_rect(clap: &avif_rust::CleanAperture, width: usize, height: usize) -> Option<Rect> {
    let fraction = |n: u32, d: u32| (d != 0).then(|| f64::from(n) / f64::from(d));
    let signed =
        |n: u32, d: u32| (d != 0).then(|| f64::from(i32::from_ne_bytes(n.to_ne_bytes())) / f64::from(d));
    let crop_width = fraction(clap.width_n, clap.width_d)?;
    let crop_height = fraction(clap.height_n, clap.height_d)?;
    let x = signed(clap.horizontal_offset_n, clap.horizontal_offset_d)? + (width as f64 - crop_width) / 2.0;
    let y = signed(clap.vertical_offset_n, clap.vertical_offset_d)? + (height as f64 - crop_height) / 2.0;
    let whole = |v: f64| v.fract() == 0.0 && v >= 0.0;
    if ![crop_width, crop_height, x, y].into_iter().all(whole)
        || crop_width == 0.0
        || crop_height == 0.0
        || x + crop_width > width as f64
        || y + crop_height > height as f64
    {
        return None;
    }
    let rect = Rect {
        x: x as usize,
        y: y as usize,
        width: crop_width as usize,
        height: crop_height as usize,
    };
    (rect
        != Rect {
            x: 0,
            y: 0,
            width,
            height,
        })
    .then_some(rect)
}

fn crop(samples: &[u16], width: usize, channels: usize, rect: &Rect) -> Vec<u16> {
    let mut out = Vec::with_capacity(rect.width * rect.height * channels);
    for y in rect.y..rect.y + rect.height {
        let from = (y * width + rect.x) * channels;
        out.extend_from_slice(&samples[from..from + rect.width * channels]);
    }
    out
}

/// `irot` (quarter turns anticlockwise) followed by `imir` (axis 0 mirrors left and right, axis 1 top and bottom),
/// as one EXIF orientation applied after the crop.
fn orientation(rotation: Option<u8>, mirror: Option<u8>) -> Orientation {
    match (rotation.unwrap_or(0) % 4, mirror) {
        (0, None) => Orientation::NoTransforms,
        (1, None) => Orientation::Rotate270,
        (2, None) => Orientation::Rotate180,
        (3, None) => Orientation::Rotate90,
        (0, Some(0)) | (2, Some(1)) => Orientation::FlipHorizontal,
        (0 | 2, Some(_)) => Orientation::FlipVertical,
        (1, Some(0)) | (3, Some(1)) => Orientation::Rotate270FlipH,
        _ => Orientation::Rotate90FlipH,
    }
}

#[cfg(test)]
mod tests;
