//! Decoded samples at the codec's own depth, and their conversion into a [`DecodedImage`].
//!
//! Every reader hands over a [`Raster`]: 1 to 4 interleaved channels (gray, gray + alpha, RGB, RGBA) of 8-bit,
//! 16-bit or float samples. Integer samples are normalised to [0, 1]; float samples pass unchanged. Nothing is
//! narrowed to 8 bits on the way.
//!
//! The conversion can write where its caller says ([`Staged::convert_into`], lot B2): the decode worker points it
//! at the shared region, so that the f16 image is never held twice. A codec that reads rows ([`RowSource`]) is
//! decoded and converted band by band, so that the image's own samples are never all held either.

use atlas_color_core::ColorDescription;
use color_management::{Prepared, Resolved, Row, SampleKind};
use decoded_image::{DecodedImage, GainMap, SourceEncoding, f16};
use image::metadata::Orientation;

use crate::DecodeError;

/// Largest finite f16: values beyond it are clamped rather than turned into infinities.
const F16_MAX: f32 = 65_504.0;
/// Channels per output pixel: straight-alpha RGBA. Rows convert as a batch, so the lookup-table path calls
/// `moxcms` once per row.
const CHANNELS_OUT: usize = 4;

/// Samples as the codec produced them.
#[derive(Debug, Clone, PartialEq)]
pub enum Samples {
    U8(Vec<u8>),
    U16(Vec<u16>),
    /// Half floats as bit patterns, as platform decoders write them and as `OpenEXR` stores them.
    F16(Vec<u16>),
    F32(Vec<f32>),
}

impl Samples {
    pub(crate) const fn len(&self) -> usize {
        match self {
            Self::U8(values) => values.len(),
            Self::U16(values) | Self::F16(values) => values.len(),
            Self::F32(values) => values.len(),
        }
    }

    const fn kind(&self) -> SampleKind {
        match self {
            Self::U8(_) => SampleKind::U8,
            Self::U16(_) => SampleKind::U16,
            Self::F16(_) | Self::F32(_) => SampleKind::Float,
        }
    }

    fn row(&self, range: std::ops::Range<usize>) -> Row<'_> {
        match self {
            Self::U8(values) => Row::U8(&values[range]),
            Self::U16(values) => Row::U16(&values[range]),
            Self::F16(values) => Row::F16(&values[range]),
            Self::F32(values) => Row::F32(&values[range]),
        }
    }

    fn get(&self, index: usize) -> f32 {
        match self {
            Self::U8(values) => f32::from(values[index]) / f32::from(u8::MAX),
            Self::U16(values) => f32::from(values[index]) / f32::from(u16::MAX),
            Self::F16(values) => f16::from_bits(values[index]).to_f32(),
            Self::F32(values) => values[index],
        }
    }
}

/// An image's samples before colour management.
#[derive(Debug, Clone, PartialEq)]
pub struct Raster {
    width: u32,
    height: u32,
    channels: usize,
    samples: Samples,
}

impl Raster {
    /// # Errors
    ///
    /// Returns [`DecodeError::Layout`] for 0 or more than 4 channels, or a sample count that does not match.
    pub fn new(width: u32, height: u32, channels: usize, samples: Samples) -> Result<Self, DecodeError> {
        let expected = usize::try_from(u64::from(width) * u64::from(height))
            .ok()
            .and_then(|pixels| pixels.checked_mul(channels));
        if !(1..=4).contains(&channels) || expected != Some(samples.len()) || width == 0 || height == 0 {
            return Err(DecodeError::Layout("sample count does not match the dimensions"));
        }
        Ok(Self {
            width,
            height,
            channels,
            samples,
        })
    }

    /// The f16 samples of the converted image: four per pixel.
    fn output_samples(&self) -> Result<usize, DecodeError> {
        output_samples(self.width, self.height)
    }
}

/// What the reader knows about the source, besides its samples.
pub struct Source {
    pub encoding: SourceEncoding,
    pub resolved: Resolved,
    pub orientation: Orientation,
    /// In the stored orientation, like the raster.
    pub gain_map: Option<GainMap>,
}

/// Converts `raster` into the working space and applies the orientation.
///
/// NaN becomes 0 and magnitudes beyond the f16 range are clamped, since the contract forbids NaN and the renderer
/// expects finite values.
///
/// # Errors
///
/// Returns a [`DecodeError`] when the conversion fails or the result breaks the decoding contract.
pub fn finish(raster: &Raster, source: Source) -> Result<DecodedImage, DecodeError> {
    let prepared = source.resolved.conversion().prepare(raster.samples.kind());
    let mut pixels = vec![f16::ZERO; raster.output_samples()?];
    let peak = convert_rows(raster, &prepared, 0, &mut pixels)?;
    let (pixels, width, height) = orient(pixels, raster.width, raster.height, source.orientation);
    let working = DecodedImage::working_description(content_peak(peak))?;
    let gain_map = source
        .gain_map
        .map(|map| orient_gain_map(&map, source.orientation))
        .transpose()?;
    Ok(DecodedImage::new(
        width,
        height,
        pixels,
        source.encoding,
        working,
        gain_map,
    )?)
}

/// Rows a codec hands over a few at a time, top to bottom, so that the image's samples are never all held: each
/// band is converted and dropped before the next is decoded.
pub trait RowSource {
    fn kind(&self) -> SampleKind;

    /// The samples of the next `rows` rows.
    ///
    /// # Errors
    ///
    /// Returns a [`DecodeError`] when the codec fails or the file ends before its last row.
    fn read_rows(&mut self, rows: usize) -> Result<Samples, DecodeError>;
}

/// Pixels of a band decoded and converted at once by a [`RowSource`]: about a megapixel, so that a band's samples
/// are small beside the image and still convert on every core.
const STREAM_BAND_PIXELS: usize = 1 << 20;

/// The samples of a staged image: decoded already, or still to read from the file.
enum Pixels {
    Whole(Raster),
    Rows {
        width: u32,
        height: u32,
        channels: usize,
        rows: Box<dyn RowSource>,
    },
}

impl Pixels {
    /// The stored size, before any orientation.
    const fn size(&self) -> (u32, u32) {
        match self {
            Self::Whole(raster) => (raster.width, raster.height),
            Self::Rows { width, height, .. } => (*width, *height),
        }
    }

    fn kind(&self) -> SampleKind {
        match self {
            Self::Whole(raster) => raster.samples.kind(),
            Self::Rows { rows, .. } => rows.kind(),
        }
    }
}

/// A file ready for its conversion to the working space.
///
/// Either its codec has run, and the file's bytes are no longer needed; or its codec reads rows, and the staged
/// image owns the file and decodes it band by band as it converts. Either way [`Self::convert_into`] writes the
/// f16 pixels where its caller wants them, and what is no longer needed is let go as soon as it can be.
pub struct Staged {
    pixels: Pixels,
    source: Source,
}

/// What a conversion says of the pixels it wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    /// After the orientation.
    pub width: u32,
    pub height: u32,
    pub encoding: SourceEncoding,
    pub working: ColorDescription,
    /// In the image's orientation.
    pub gain_map: Option<GainMap>,
}

impl Staged {
    pub(crate) const fn new(raster: Raster, source: Source) -> Self {
        Self {
            pixels: Pixels::Whole(raster),
            source,
        }
    }

    /// An image whose rows `rows` reads from the file, top to bottom as stored.
    pub(crate) fn of_rows(
        width: u32,
        height: u32,
        channels: usize,
        rows: Box<dyn RowSource>,
        source: Source,
    ) -> Result<Self, DecodeError> {
        if !(1..=4).contains(&channels) || width == 0 || height == 0 {
            return Err(DecodeError::Layout("rows cannot be staged for this image"));
        }
        Ok(Self {
            pixels: Pixels::Rows {
                width,
                height,
                channels,
                rows,
            },
            source,
        })
    }

    /// The f16 samples the pixels take: four per pixel, whatever the orientation.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError::Layout`] when the count does not fit in memory.
    pub fn pixel_samples(&self) -> Result<usize, DecodeError> {
        let (width, height) = self.pixels.size();
        output_samples(width, height)
    }

    /// The f16 samples the gain map takes, zero without one.
    #[must_use]
    pub fn gain_map_samples(&self) -> usize {
        self.source.gain_map.as_ref().map_or(0, |map| map.samples().len())
    }

    /// Converts into a [`DecodedImage`] that owns its pixels.
    ///
    /// # Errors
    ///
    /// Same as [`Self::convert_into`].
    pub fn finish(self) -> Result<DecodedImage, DecodeError> {
        match self.pixels {
            Pixels::Whole(raster) => finish(&raster, self.source),
            Pixels::Rows { .. } => {
                let mut pixels = vec![f16::ZERO; self.pixel_samples()?];
                let converted = self.convert_into(&mut pixels)?;
                Ok(DecodedImage::new(
                    converted.width,
                    converted.height,
                    pixels,
                    converted.encoding,
                    converted.working,
                    converted.gain_map,
                )?)
            }
        }
    }

    /// Converts into `pixels`, which must hold exactly [`Self::pixel_samples`]: straight-alpha RGBA f16 in the
    /// working space, oriented. The codec's samples are freed as soon as they are converted.
    ///
    /// NaN becomes 0 and magnitudes beyond the f16 range are clamped, as in [`finish`].
    ///
    /// # Errors
    ///
    /// Returns a [`DecodeError`] when `pixels` has another size, the conversion fails or the result breaks the
    /// decoding contract.
    pub fn convert_into(self, pixels: &mut [f16]) -> Result<Converted, DecodeError> {
        self.convert_into_while(pixels, &|| true)
    }

    /// [`Self::convert_into`], given up as soon as `wanted` answers `false`. It is asked before each band of an
    /// image converted a band at a time, where a band is also the codec's work for these rows; an upright image
    /// decoded whole converts in one pass and is asked once.
    ///
    /// # Errors
    ///
    /// As [`Self::convert_into`], and [`DecodeError::Stopped`] when `wanted` answered `false`: `pixels` is then
    /// partly written.
    pub fn convert_into_while(
        self,
        pixels: &mut [f16],
        wanted: &dyn Fn() -> bool,
    ) -> Result<Converted, DecodeError> {
        if pixels.len() != self.pixel_samples()? {
            return Err(DecodeError::Layout("the output does not match the dimensions"));
        }
        let Self {
            pixels: staged,
            source,
        } = self;
        let (stored_width, stored_height) = staged.size();
        // The conversion takes the samples and frees them as it returns.
        let peak = convert_pixels_while(staged, &source, STREAM_BAND_PIXELS, pixels, wanted)?;
        let (width, height) = turned_size(stored_width, stored_height, source.orientation);
        let working = DecodedImage::working_description(content_peak(peak))?;
        let gain_map = source
            .gain_map
            .map(|map| orient_gain_map(&map, source.orientation))
            .transpose()?;
        Ok(Converted {
            width,
            height,
            encoding: source.encoding,
            working,
            gain_map,
        })
    }
}

/// Converts staged samples into `pixels`, turned as the source's orientation says, and returns the peak of the
/// colours.
///
/// An upright image decoded whole converts in one pass. Rows still to read are decoded and converted a band of
/// `band_pixels` at a time, so that only one band of the codec's samples is held. A turned image is converted a band
/// at a time too, into a scratch band that is then put in its place: no second copy of the image is held, which
/// a turn of the whole image needed.
#[cfg(test)]
fn convert_pixels(
    staged: Pixels,
    source: &Source,
    band_pixels: usize,
    pixels: &mut [f16],
) -> Result<f32, DecodeError> {
    convert_pixels_while(staged, source, band_pixels, pixels, &|| true)
}

/// [`convert_pixels`], given up with [`DecodeError::Stopped`] as soon as `wanted` answers `false`: it is asked once
/// before the work, and before each band.
fn convert_pixels_while(
    mut staged: Pixels,
    source: &Source,
    band_pixels: usize,
    pixels: &mut [f16],
    wanted: &dyn Fn() -> bool,
) -> Result<f32, DecodeError> {
    if !wanted() {
        return Err(DecodeError::Stopped);
    }
    let prepared = source.resolved.conversion().prepare(staged.kind());
    let turned = source.orientation != Orientation::NoTransforms;
    if let (Pixels::Whole(raster), false) = (&staged, turned) {
        return convert_rows(raster, &prepared, 0, pixels);
    }
    let (stored_width, stored_height) = staged.size();
    let width = usize::try_from(stored_width).map_err(|_| DecodeError::Layout("width"))?;
    let height = usize::try_from(stored_height).map_err(|_| DecodeError::Layout("height"))?;
    let row_samples = width * CHANNELS_OUT;
    let band_rows = (band_pixels / width).max(1);
    let mut scratch = vec![
        f16::ZERO;
        if turned {
            band_rows.min(height) * row_samples
        } else {
            0
        }
    ];
    let mut peak = 0.0_f32;
    for first_row in (0..height).step_by(band_rows) {
        if !wanted() {
            return Err(DecodeError::Stopped);
        }
        let rows_here = band_rows.min(height - first_row);
        let output = if turned {
            &mut scratch[..rows_here * row_samples]
        } else {
            &mut pixels[first_row * row_samples..][..rows_here * row_samples]
        };
        let band_peak = match &mut staged {
            Pixels::Whole(raster) => convert_rows(raster, &prepared, first_row, output)?,
            Pixels::Rows { rows, channels, .. } => {
                let samples = rows.read_rows(rows_here)?;
                let band_height = u32::try_from(rows_here).map_err(|_| DecodeError::Layout("band height"))?;
                let band = Raster::new(stored_width, band_height, *channels, samples)?;
                convert_rows(&band, &prepared, 0, output)?
            }
        };
        peak = peak.max(band_peak);
        if turned {
            place_rows(
                &scratch[..rows_here * row_samples],
                first_row,
                (width, height),
                source.orientation,
                CHANNELS_OUT,
                pixels,
            );
        }
    }
    Ok(peak)
}

/// The f16 samples of a converted image of this size: four per pixel.
fn output_samples(width: u32, height: u32) -> Result<usize, DecodeError> {
    usize::try_from(u64::from(width) * u64::from(height))
        .ok()
        .and_then(|pixels| pixels.checked_mul(CHANNELS_OUT))
        .ok_or(DecodeError::Layout("the image does not fit in memory"))
}

/// Converts the rows of `raster` from `first_row` that fill `pixels`, in the stored orientation and on every core,
/// and returns the peak of their colours.
fn convert_rows(
    raster: &Raster,
    prepared: &Prepared<'_>,
    first_row: usize,
    pixels: &mut [f16],
) -> Result<f32, DecodeError> {
    let width = usize::try_from(raster.width).map_err(|_| DecodeError::Layout("width"))?;
    let height = pixels.len() / (width * CHANNELS_OUT);
    let stored = usize::try_from(raster.height).map_err(|_| DecodeError::Layout("height"))?;
    if height == 0 || first_row + height > stored {
        return Err(DecodeError::Layout("rows outside the image"));
    }
    let rows_per_band = height.div_ceil(bands(width * height));
    let peaks: Vec<Result<f32, DecodeError>> = std::thread::scope(|scope| {
        let handles: Vec<_> = pixels
            .chunks_mut(rows_per_band * width * CHANNELS_OUT)
            .enumerate()
            .map(|(band, output)| {
                scope.spawn(move || convert_band(raster, prepared, first_row + band * rows_per_band, output))
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or(Err(DecodeError::Layout("a conversion thread panicked")))
            })
            .collect()
    });
    let mut peak = 0.0_f32;
    for band_peak in peaks {
        peak = peak.max(band_peak?);
    }
    Ok(peak)
}

/// The gain map follows the image it applies to.
fn orient_gain_map(map: &GainMap, orientation: Orientation) -> Result<GainMap, DecodeError> {
    let (samples, width, height) = orient_samples(
        map.samples().to_vec(),
        map.width(),
        map.height(),
        orientation,
        usize::from(map.channels()),
    );
    Ok(GainMap::new(
        width,
        height,
        map.channels(),
        samples,
        map.metadata().clone(),
        map.application_primaries(),
    )?)
}

/// Images below this many pixels convert on the calling thread: spawning costs more than it saves.
const PARALLEL_MIN_PIXELS: usize = 1 << 18;
/// At most this many bands, whatever the core count.
const MAX_BANDS: usize = 16;

fn bands(pixels: usize) -> usize {
    if pixels < PARALLEL_MIN_PIXELS {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_BANDS))
}

/// Converts the rows from `first_row` that fill `output`, and returns their peak.
fn convert_band(
    raster: &Raster,
    prepared: &Prepared<'_>,
    first_row: usize,
    output: &mut [f16],
) -> Result<f32, DecodeError> {
    let width = raster.width as usize;
    let channels = raster.channels;
    let mut rgb = vec![0.0_f32; width * 3];
    let mut peak = 0.0_f32;
    // Without an alpha channel every pixel is opaque: nothing to read per pixel.
    let opaque = !channels.is_multiple_of(2);
    for (offset, output_row) in output.chunks_exact_mut(width * CHANNELS_OUT).enumerate() {
        let start = (first_row + offset) * width * channels;
        prepared.convert_row(
            raster.samples.row(start..start + width * channels),
            channels,
            &mut rgb,
        )?;
        for (x, (pixel, colour)) in output_row
            .as_chunks_mut::<CHANNELS_OUT>()
            .0
            .iter_mut()
            .zip(rgb.as_chunks::<3>().0.iter())
            .enumerate()
        {
            for (channel, &value) in pixel.iter_mut().zip(colour) {
                *channel = sanitised(value);
                if value.is_finite() {
                    peak = peak.max(value.min(F16_MAX));
                }
            }
            pixel[3] = if opaque {
                f16::ONE
            } else {
                sanitised(raster.samples.get(start + x * channels + channels - 1))
            };
        }
    }
    Ok(peak)
}

/// Peaks within one f16 step of reference white are SDR white that colour conversion rounded up (ICC colorants are
/// s15Fixed16), not highlights.
const SDR_WHITE_TOLERANCE: f32 = 2e-3;

/// The relative peak the working description records: 1.0 for SDR content.
fn content_peak(peak: f32) -> f32 {
    if peak <= 1.0 + SDR_WHITE_TOLERANCE {
        1.0
    } else {
        peak
    }
}

/// A working-space value as the f16 the image holds: NaN becomes 0, and a magnitude beyond the f16 range its end.
#[inline]
fn sanitised(value: f32) -> f16 {
    f16::from_f32(if value.is_nan() {
        0.0
    } else {
        value.clamp(-F16_MAX, F16_MAX)
    })
}

/// Applies an EXIF orientation to RGBA pixels.
#[must_use]
pub fn orient(pixels: Vec<f16>, width: u32, height: u32, orientation: Orientation) -> (Vec<f16>, u32, u32) {
    orient_samples(pixels, width, height, orientation, CHANNELS_OUT)
}

/// Applies an EXIF orientation to interleaved samples of `channels` channels.
fn orient_samples(
    pixels: Vec<f16>,
    width: u32,
    height: u32,
    orientation: Orientation,
    channels: usize,
) -> (Vec<f16>, u32, u32) {
    if orientation == Orientation::NoTransforms {
        return (pixels, width, height);
    }
    let mut out = vec![f16::ZERO; pixels.len()];
    let (width, height) = orient_into(&pixels, width, height, orientation, channels, &mut out);
    (out, width, height)
}

/// Writes `pixels` turned by `orientation` into `out`, which has the same length, and returns the turned size.
fn orient_into(
    pixels: &[f16],
    width: u32,
    height: u32,
    orientation: Orientation,
    channels: usize,
    out: &mut [f16],
) -> (u32, u32) {
    place_rows(
        pixels,
        0,
        (width as usize, height as usize),
        orientation,
        channels,
        out,
    );
    turned_size(width, height, orientation)
}

/// Whether `orientation` exchanges width and height.
const fn swaps(orientation: Orientation) -> bool {
    matches!(
        orientation,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    )
}

/// The size of an image of `width × height` once turned by `orientation`.
const fn turned_size(width: u32, height: u32, orientation: Orientation) -> (u32, u32) {
    if swaps(orientation) {
        (height, width)
    } else {
        (width, height)
    }
}

/// Writes `rows`, the stored rows from `first_row` of an image of `width × height`, where `orientation` puts
/// them in `out`, which holds the whole turned image.
fn place_rows(
    rows: &[f16],
    first_row: usize,
    (w, h): (usize, usize),
    orientation: Orientation,
    channels: usize,
    out: &mut [f16],
) {
    let out_width = if swaps(orientation) { h } else { w };
    for (offset, row) in rows.chunks_exact(w * channels).enumerate() {
        let y = first_row + offset;
        for (x, pixel) in row.chunks_exact(channels).enumerate() {
            let (dx, dy) = match orientation {
                Orientation::NoTransforms => (x, y),
                Orientation::FlipHorizontal => (w - 1 - x, y),
                Orientation::FlipVertical => (x, h - 1 - y),
                Orientation::Rotate180 => (w - 1 - x, h - 1 - y),
                Orientation::Rotate90 => (h - 1 - y, x),
                Orientation::Rotate270 => (y, w - 1 - x),
                Orientation::Rotate90FlipH => (y, x),
                Orientation::Rotate270FlipH => (h - 1 - y, w - 1 - x),
            };
            let to = (dy * out_width + dx) * channels;
            out[to..to + channels].copy_from_slice(pixel);
        }
    }
}

#[cfg(test)]
mod tests;
