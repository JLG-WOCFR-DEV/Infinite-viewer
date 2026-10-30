//! One adapter per candidate decoder. Each returns working-space RGB (linear Rec.2020, 1.0 = 203 cd/m²) through the
//! same `color-management` conversion, so the candidates differ only by their decoding.

use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use color_management::{Declaration, Row, SampleKind, resolve};

/// A container the candidates decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Avif,
    JpegXl,
}

/// Candidates per container. `imageio` exists on macOS only.
pub const CANDIDATES: &[(&str, Container)] = &[
    ("avif-rust-0.0.6", Container::Avif),
    ("avif-rust-0.1.2", Container::Avif),
    ("dav1d", Container::Avif),
    ("dav1d+avif-rust", Container::Avif),
    ("imageio", Container::Avif),
    ("jxl-oxide", Container::JpegXl),
    ("imageio", Container::JpegXl),
    ("media-decode", Container::Avif),
    ("media-decode", Container::JpegXl),
];

/// A decoded image in the working space.
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<f32>,
    pub source_bits: u8,
    /// What the decoder reported about the colour, for the report.
    pub signal: String,
    /// Time spent in the decoder alone, before the colour conversion.
    pub codec_ms: f64,
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// Converts interleaved samples with `channels` channels into working-space RGB.
fn to_working(
    declaration: Declaration<'_>,
    row_samples: Samples<'_>,
    width: usize,
    channels: usize,
) -> Result<Vec<f32>, String> {
    let resolved = resolve(declaration);
    let kind = match row_samples {
        Samples::U16(_) => SampleKind::U16,
        Samples::F32(_) => SampleKind::Float,
    };
    let prepared = resolved.conversion().prepare(kind);
    let pixels = match row_samples {
        Samples::U16(values) => values.len(),
        Samples::F32(values) => values.len(),
    } / channels;
    let mut out = vec![0.0; pixels * 3];
    for (y, out_row) in out.chunks_exact_mut(width * 3).enumerate() {
        let range = y * width * channels..(y + 1) * width * channels;
        let row = match row_samples {
            Samples::U16(values) => Row::U16(&values[range]),
            Samples::F32(values) => Row::F32(&values[range]),
        };
        prepared
            .convert_row(row, channels, out_row)
            .map_err(|e| e.to_string())?;
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum Samples<'a> {
    U16(&'a [u16]),
    F32(&'a [f32]),
}

/// Decodes `bytes` with `candidate`, catching decoder panics as failures.
///
/// # Errors
///
/// Returns the decoder's message, or `"panicked"` when it panicked.
pub fn decode(candidate: &str, container: Container, bytes: &[u8]) -> Result<Decoded, String> {
    catch_unwind(AssertUnwindSafe(|| match (candidate, container) {
        ("avif-rust-0.0.6", Container::Avif) => avif_rust_0_0_6(bytes),
        ("avif-rust-0.1.2", Container::Avif) => avif_rust_0_1_2(bytes),
        ("dav1d", Container::Avif) => dav1d(bytes),
        ("dav1d+avif-rust", Container::Avif) => dav1d_avif_rust_container(bytes),
        ("jxl-oxide", Container::JpegXl) => jxl_oxide(bytes),
        ("media-decode", _) => media_decode_v2(bytes),
        #[cfg(target_os = "macos")]
        ("imageio", _) => imageio(bytes),
        _ => Err(format!("no candidate {candidate} for {container:?}")),
    }))
    .unwrap_or_else(|_| Err("panicked".to_owned()))
}

fn cicp(primaries: u16, transfer: u16, matrix: u16, full_range: bool) -> Declaration<'static> {
    let code = |v: u16| u8::try_from(v).unwrap_or(2);
    Declaration::Cicp {
        primaries: code(primaries),
        transfer: code(transfer),
        matrix: code(matrix),
        full_range,
    }
}

/// `avif-rust`'s own AV1 decoder, read through its raw YUV planes with the same conversion and container colour as
/// the libdav1d adapter. Its RGBA API is left out: it tone-maps PQ and HLG to SDR and converts ICC-tagged images to
/// clipped sRGB, so no version of it can feed the HDR working space.
macro_rules! avif_rust_planes {
    ($name:ident, $krate:ident) => {
        fn $name(bytes: &[u8]) -> Result<Decoded, String> {
            let start = Instant::now();
            let frame = $krate::decode_frame_bytes(bytes).map_err(|e| e.to_string())?;
            let config = &frame.color_config;
            let colour = frame.color_information.as_ref();
            let nclx = colour.and_then($krate::ColorInformation::nclx);
            let icc = colour.and_then($krate::ColorInformation::icc_profile);
            let bitstream = config.color_description.map_or([2, 2, 2], |d| {
                [
                    d.color_primaries,
                    d.transfer_characteristics,
                    d.matrix_coefficients,
                ]
            });
            let (matrix, full) = nclx.map_or(
                (
                    bitstream[2],
                    matches!(config.color_range, $krate::av1::ColorRange::Full),
                ),
                |n| {
                    (
                        u8::try_from(n.matrix_coefficients).unwrap_or(2),
                        n.full_range_flag,
                    )
                },
            );
            let buffers = &frame.buffers;
            let yuv = Yuv {
                width: buffers.width,
                height: buffers.height,
                bits: config.bit_depth,
                shift: (
                    usize::from(config.subsampling_x),
                    usize::from(config.subsampling_y),
                ),
                monochrome: config.monochrome,
                matrix,
                full,
            };
            let rgb16 = yuv_to_rgb16(yuv, |plane, x, y| {
                let plane = &buffers.planes[plane];
                f32::from(plane.samples[y * plane.layout.width + x])
            });
            let codec_ms = milliseconds(start);
            let nclx = nclx.map(|n| {
                [
                    n.color_primaries,
                    n.transfer_characteristics,
                    n.matrix_coefficients,
                ]
            });
            let (declaration, signal) = container_colour(icc, nclx, bitstream);
            let rgb = to_working(declaration, Samples::U16(&rgb16), buffers.width, 3)?;
            Ok(Decoded {
                width: u32::try_from(buffers.width).map_err(|e| e.to_string())?,
                height: u32::try_from(buffers.height).map_err(|e| e.to_string())?,
                rgb,
                source_bits: config.bit_depth,
                signal,
                codec_ms,
            })
        }
    };
}

avif_rust_planes!(avif_rust_0_0_6, avif_rust);
avif_rust_planes!(avif_rust_0_1_2, avif_rust_next);

/// The colour of an AVIF item: its ICC profile, else its nclx property, else the AV1 sequence header. The samples
/// are already RGB, so the matrix is identity.
fn container_colour(
    icc: Option<&[u8]>,
    nclx: Option<[u16; 3]>,
    bitstream: [u8; 3],
) -> (Declaration<'_>, String) {
    match (icc, nclx) {
        (Some(profile), _) => (Declaration::Icc(profile), "container icc".to_owned()),
        (None, Some([primaries, transfer, matrix])) => (
            cicp(primaries, transfer, 0, true),
            format!("nclx {primaries}/{transfer}/{matrix}"),
        ),
        (None, None) => (
            cicp(u16::from(bitstream[0]), u16::from(bitstream[1]), 0, true),
            format!("bitstream {}/{}", bitstream[0], bitstream[1]),
        ),
    }
}

/// Kr and Kb of a YCbCr matrix (H.273 table 4); identity (GBR) is handled apart. Unspecified reads as BT.601.
const fn luma_weights(matrix: u8) -> (f32, f32) {
    match matrix {
        1 => (0.2126, 0.0722),
        9 | 10 => (0.2627, 0.0593),
        4 => (0.30, 0.11),
        7 => (0.212, 0.087),
        _ => (0.299, 0.114),
    }
}

/// The layout and signalling of a YUV picture, for [`yuv_to_rgb16`].
#[derive(Clone, Copy)]
struct Yuv {
    width: usize,
    height: usize,
    bits: u8,
    /// Horizontal and vertical chroma subsampling shifts.
    shift: (usize, usize),
    monochrome: bool,
    matrix: u8,
    full: bool,
}

/// Converts a YUV picture to full-range RGB16 with the nearest chroma sample, as a product integration would have
/// to write it. `sample(plane, x, y)` reads plane 0 (Y), 1 (Cb) or 2 (Cr) in that plane's own coordinates.
fn yuv_to_rgb16(yuv: Yuv, sample: impl Fn(usize, usize, usize) -> f32) -> Vec<u16> {
    let Yuv {
        width,
        height,
        bits,
        shift: (sx, sy),
        monochrome,
        matrix,
        full,
    } = yuv;
    let max = f32::from(u16::try_from((1_u32 << bits) - 1).unwrap_or(u16::MAX));
    let scale = f32::from(u16::try_from(1_u32 << bits.saturating_sub(8)).unwrap_or(1));
    let (kr, kb) = luma_weights(matrix);
    let kg = 1.0 - kr - kb;
    let mut rgb16 = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let luma = sample(0, x, y);
            let (cb, cr) = if monochrome {
                (0.0, 0.0)
            } else {
                (sample(1, x >> sx, y >> sy), sample(2, x >> sx, y >> sy))
            };
            let (luma, cb, cr) = if full {
                (luma / max, cb / max - 0.5, cr / max - 0.5)
            } else {
                (
                    (luma - 16.0 * scale) / (219.0 * scale),
                    (cb - 128.0 * scale) / (224.0 * scale),
                    (cr - 128.0 * scale) / (224.0 * scale),
                )
            };
            let rgb = if matrix == 0 {
                // Identity: the planes hold G, B and R.
                [cr + 0.5, luma, cb + 0.5]
            } else {
                let r = 2.0f32.mul_add(cr * (1.0 - kr), luma);
                let b = 2.0f32.mul_add(cb * (1.0 - kb), luma);
                [r, (luma - kr * r - kb * b) / kg, b]
            };
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to [0, 65535]"
            )]
            rgb16.extend(rgb.map(|v| (v.clamp(0.0, 1.0) * 65_535.0).round() as u16));
        }
    }
    rgb16
}

/// One AV1 picture decoded by libdav1d and converted to full-range RGB16 by [`yuv_to_rgb16`].
struct Picture {
    width: usize,
    height: usize,
    bits: u8,
    rgb16: Vec<u16>,
    /// Primaries, transfer and matrix from the AV1 sequence header.
    bitstream: [u8; 3],
    full_range: bool,
}

/// Decodes one AV1 payload. `nclx` (from the container) overrides the bitstream's matrix and range, as MIAF
/// gives the `colr` property precedence.
fn dav1d_picture(payload: Vec<u8>, nclx: Option<(u8, bool)>) -> Result<Picture, String> {
    use dav1d::PlanarImageComponent as Plane;

    let mut settings = dav1d::Settings::new();
    settings.set_max_frame_delay(1);
    let mut decoder = dav1d::Decoder::with_settings(&settings).map_err(|e| e.to_string())?;
    match decoder.send_data(payload, None, None, None) {
        Ok(()) | Err(dav1d::Error::Again) => {}
        Err(error) => return Err(error.to_string()),
    }
    let mut attempts = 0;
    let picture = loop {
        attempts += 1;
        if attempts > 64 {
            return Err("libdav1d returned no picture".to_owned());
        }
        match decoder.get_picture() {
            Ok(picture) => break picture,
            Err(dav1d::Error::Again) => match decoder.send_pending_data() {
                Ok(()) | Err(dav1d::Error::Again) => {}
                Err(error) => return Err(error.to_string()),
            },
            Err(error) => return Err(error.to_string()),
        }
    };
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let bits = picture.bit_depth();
    let layout = picture.pixel_layout();
    let (sx, sy) = match layout {
        dav1d::PixelLayout::I420 => (1, 1),
        dav1d::PixelLayout::I422 => (1, 0),
        dav1d::PixelLayout::I444 | dav1d::PixelLayout::I400 => (0, 0),
    };
    let monochrome = layout == dav1d::PixelLayout::I400;
    let bitstream = [
        picture.color_primaries() as u8,
        picture.transfer_characteristic() as u8,
        picture.matrix_coefficients() as u8,
    ];
    let (matrix, full) = nclx.unwrap_or((
        bitstream[2],
        picture.color_range() == dav1d::pixel::YUVRange::Full,
    ));
    let planes = [Plane::Y, Plane::U, Plane::V].map(|p| (picture.plane(p), picture.stride(p) as usize));
    let sample = |plane: usize, x: usize, y: usize| -> f32 {
        let (data, stride) = &planes[plane];
        if bits > 8 {
            let at = y * stride + x * 2;
            f32::from(u16::from_le_bytes([data[at], data[at + 1]]))
        } else {
            f32::from(data[y * stride + x])
        }
    };
    let bits = u8::try_from(bits).unwrap_or(0);
    let yuv = Yuv {
        width,
        height,
        bits,
        shift: (sx, sy),
        monochrome,
        matrix,
        full,
    };
    let rgb16 = yuv_to_rgb16(yuv, sample);
    Ok(Picture {
        width,
        height,
        bits,
        rgb16,
        bitstream,
        full_range: full,
    })
}

/// libdav1d with `avif-parse` for the container: the `dav1d` crate's own pairing.
fn dav1d(bytes: &[u8]) -> Result<Decoded, String> {
    let start = Instant::now();
    let avif = avif_parse::read_avif(&mut Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let picture = dav1d_picture(avif.primary_item.to_vec(), None)?;
    let codec_ms = milliseconds(start);
    let [primaries, transfer, matrix] = picture.bitstream;
    let rgb = to_working(
        cicp(u16::from(primaries), u16::from(transfer), 0, true),
        Samples::U16(&picture.rgb16),
        picture.width,
        3,
    )?;
    Ok(Decoded {
        width: u32::try_from(picture.width).map_err(|e| e.to_string())?,
        height: u32::try_from(picture.height).map_err(|e| e.to_string())?,
        rgb,
        source_bits: picture.bits,
        signal: format!(
            "bitstream {primaries}/{transfer}/{matrix} {}",
            if picture.full_range { "full" } else { "limited" }
        ),
        codec_ms,
    })
}

/// libdav1d for the AV1 payloads, with `avif-rust`'s container parser for items, grids and the `colr` property
/// (nclx, or an ICC profile converted by `color-management`, unclamped).
fn dav1d_avif_rust_container(bytes: &[u8]) -> Result<Decoded, String> {
    let start = Instant::now();
    let info = avif_rust::container::parse_avif(bytes).map_err(|e| e.to_string())?;
    let colour = info.color_information.as_ref();
    let nclx = colour.and_then(avif_rust::ColorInformation::nclx);
    let icc = colour.and_then(avif_rust::ColorInformation::icc_profile);
    let override_matrix = nclx.map(|n| {
        (
            u8::try_from(n.matrix_coefficients).unwrap_or(2),
            n.full_range_flag,
        )
    });
    let (width, height, bits, rgb16, bitstream) = if let Some(grid) = &info.primary_grid {
        let (out_w, out_h) = (grid.output_width as usize, grid.output_height as usize);
        let mut out = vec![0_u16; out_w * out_h * 3];
        let (mut bits, mut bitstream) = (0, [2, 2, 2]);
        for (index, cell) in grid.cells.iter().enumerate() {
            let picture = dav1d_picture(cell.payload.clone(), override_matrix)?;
            let (row, column) = (
                index / usize::from(grid.columns),
                index % usize::from(grid.columns),
            );
            let (x0, y0) = (column * picture.width, row * picture.height);
            for y in 0..picture.height {
                if y0 + y >= out_h {
                    break;
                }
                let span = picture.width.min(out_w.saturating_sub(x0));
                let from = y * picture.width * 3;
                let to = ((y0 + y) * out_w + x0) * 3;
                out[to..to + span * 3].copy_from_slice(&picture.rgb16[from..from + span * 3]);
            }
            (bits, bitstream) = (picture.bits, picture.bitstream);
        }
        (out_w, out_h, bits, out, bitstream)
    } else {
        let picture = dav1d_picture(info.primary_item_payload.clone(), override_matrix)?;
        (
            picture.width,
            picture.height,
            picture.bits,
            picture.rgb16,
            picture.bitstream,
        )
    };
    let codec_ms = milliseconds(start);
    let nclx = nclx.map(|n| {
        [
            n.color_primaries,
            n.transfer_characteristics,
            n.matrix_coefficients,
        ]
    });
    let (declaration, signal) = container_colour(icc, nclx, bitstream);
    let rgb = to_working(declaration, Samples::U16(&rgb16), width, 3)?;
    Ok(Decoded {
        width: u32::try_from(width).map_err(|e| e.to_string())?,
        height: u32::try_from(height).map_err(|e| e.to_string())?,
        rgb,
        source_bits: bits,
        signal,
        codec_ms,
    })
}

/// `jxl-oxide`, as the product configures it (no default features).
fn jxl_oxide(bytes: &[u8]) -> Result<Decoded, String> {
    let start = Instant::now();
    let image = jxl_oxide::JxlImage::builder()
        .read(Cursor::new(bytes))
        .map_err(|e| e.to_string())?;
    let render = image.render_frame(0).map_err(|e| e.to_string())?;
    let frame = render.image_all_channels();
    let codec_ms = milliseconds(start);
    let colour_channels = if image.pixel_format().is_grayscale() { 1 } else { 3 };
    let stride = frame.channels();
    let (width, height) = (frame.width(), frame.height());
    let samples: Vec<f32> = frame
        .buf()
        .chunks_exact(stride)
        .flat_map(|pixel| pixel[..colour_channels].iter().copied())
        .collect();
    // A non-XYB image renders in its original colour space. `rendered_icc()` would describe it with a profile that
    // jxl-oxide synthesises, whose colorants are wrong for an ICC-tagged image (measured with 0.12.6), so the
    // original profile is used.
    let xyb = image.image_header().metadata.xyb_encoded;
    let icc;
    let (declaration, signal) = match (image.rendered_cicp(), image.original_icc()) {
        (_, Some(original)) if !xyb => (Declaration::Icc(original), "original icc".to_owned()),
        (Some([p, t, m, r]), _) => (
            cicp(u16::from(p), u16::from(t), u16::from(m), r != 0),
            format!("cicp {p}/{t}"),
        ),
        (None, _) => {
            icc = image.rendered_icc();
            (Declaration::Icc(&icc), "rendered icc".to_owned())
        }
    };
    let rgb = to_working(declaration, Samples::F32(&samples), width, colour_channels)?;
    Ok(Decoded {
        width: u32::try_from(width).map_err(|e| e.to_string())?,
        height: u32::try_from(height).map_err(|e| e.to_string())?,
        rgb,
        source_bits: u8::try_from(image.image_header().metadata.bit_depth.bits_per_sample()).unwrap_or(0),
        signal,
        codec_ms,
    })
}

/// The product's wrappers (decisions D10 and D11) through `media_decode::decode_working`.
fn media_decode_v2(bytes: &[u8]) -> Result<Decoded, String> {
    let start = Instant::now();
    let image =
        media_decode::decode_working(bytes, media_decode::Limits::default()).map_err(|e| e.to_string())?;
    let rgb = image
        .pixels()
        .chunks_exact(4)
        .flat_map(|pixel| pixel[..3].iter().map(|value| value.to_f32()))
        .collect();
    Ok(Decoded {
        width: image.width(),
        height: image.height(),
        rgb,
        source_bits: image.source().bits_per_sample(),
        signal: format!("{:?}", image.source().signal()),
        codec_ms: milliseconds(start),
    })
}

/// `ImageIO` through `ColorSync` into extended linear Rec.2020, as P2.2 decodes HEIF.
#[cfg(target_os = "macos")]
fn imageio(bytes: &[u8]) -> Result<Decoded, String> {
    let start = Instant::now();
    let decoded =
        atlas_platform_image_codec::decode_apple_float(bytes, u64::MAX).map_err(|e| e.to_string())?;
    let orientation = image::metadata::Orientation::from_exif(decoded.orientation_exif)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let pixels = decoded
        .rgba_f16
        .iter()
        .copied()
        .map(half::f16::from_bits)
        .collect();
    let (pixels, width, height) = media_decode::orient(pixels, decoded.width, decoded.height, orientation);
    let rgb = pixels
        .chunks_exact(4)
        .flat_map(|pixel| pixel[..3].iter().map(|value| value.to_f32()))
        .collect();
    Ok(Decoded {
        width,
        height,
        rgb,
        source_bits: decoded.source_bits.unwrap_or(0),
        signal: if decoded.itur_2100_transfer {
            "BT.2100 by ColorSync"
        } else {
            "by ColorSync"
        }
        .to_owned(),
        codec_ms: milliseconds(start),
    })
}
