use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;

use atlas_color_core::primaries::Primaries;
use color_management::SampleKind;
use decoded_image::{GainMap, GainMapChannel, GainMapMetadata, f16};
use image::metadata::Orientation;

use super::{
    Pixels, Raster, RowSource, Samples, content_peak, convert_pixels, convert_pixels_while, finish,
    orient_gain_map, turned_size,
};
use crate::DecodeError;
use crate::readers::plain_source;

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn a_gain_map_turns_with_its_image() -> TestResult {
    let channel = GainMapChannel::new(0.0, 1.0, 1.0, 0.0, 0.0)?;
    let metadata = GainMapMetadata::new(0.0, 1.0, true, vec![channel])?;
    let samples = [0.25, 0.75].map(f16::from_f32).to_vec();
    let map = GainMap::new(2, 1, 1, samples, metadata, Primaries::Srgb)?;
    let turned = orient_gain_map(&map, Orientation::Rotate90)?;
    assert_eq!((turned.width(), turned.height()), (1, 2));
    assert_eq!(turned.samples(), map.samples());
    let flipped = orient_gain_map(&map, Orientation::FlipHorizontal)?;
    assert_eq!(flipped.samples()[0], map.samples()[1]);
    Ok(())
}

#[test]
fn rounding_above_white_is_not_hdr() {
    // Regression: ICC-converted SDR photos peaked at 1.0006 and were described as HDR.
    assert!((content_peak(1.000_6) - 1.0).abs() < f32::EPSILON);
    assert!((content_peak(0.4) - 1.0).abs() < f32::EPSILON);
    assert!((content_peak(1.01) - 1.01).abs() < f32::EPSILON);
}

const ORIENTATIONS: [Orientation; 8] = [
    Orientation::NoTransforms,
    Orientation::FlipHorizontal,
    Orientation::FlipVertical,
    Orientation::Rotate180,
    Orientation::Rotate90,
    Orientation::Rotate270,
    Orientation::Rotate90FlipH,
    Orientation::Rotate270FlipH,
];

/// A width and a height that no band size below divides, so the last band is short.
const SIZE: (u32, u32) = (13, 11);

/// 16-bit RGBA samples that differ at every pixel and channel.
fn samples() -> Vec<u16> {
    let count = u16::try_from(SIZE.0 * SIZE.1 * 4).unwrap_or(u16::MAX);
    (0..count).map(|index| index.wrapping_mul(113)).collect()
}

/// What a [`Rows`] was asked for: the rows of its largest request, and the samples it handed over.
type Asked = Rc<Cell<(usize, usize)>>;

/// Hands the samples over a few rows at a time, and records what it was asked for.
struct Rows {
    samples: Vec<u16>,
    next: usize,
    asked: Asked,
}

impl Rows {
    fn new(asked: &Asked) -> Self {
        Self {
            samples: samples(),
            next: 0,
            asked: Rc::clone(asked),
        }
    }
}

impl RowSource for Rows {
    fn kind(&self) -> SampleKind {
        SampleKind::U16
    }

    fn read_rows(&mut self, rows: usize) -> Result<Samples, DecodeError> {
        let count = rows * SIZE.0 as usize * 4;
        let band = self
            .samples
            .get(self.next..self.next + count)
            .ok_or(DecodeError::Layout("more rows than the image has"))?;
        self.next += count;
        self.asked.set((self.asked.get().0.max(rows), self.next));
        Ok(Samples::U16(band.to_vec()))
    }
}

/// Lot B2 converts a turned image band by band into its place, and reads rows band by band, instead of turning
/// a second copy of the whole image. For every orientation and several band sizes, both give the pixels of the
/// one-step conversion, which turns the whole image at once.
#[test]
fn bands_put_in_place_are_the_whole_image_turned_at_once() -> TestResult {
    let (width, height) = SIZE;
    for orientation in ORIENTATIONS {
        let source = || plain_source("tiff", 16, false, None, orientation);
        let raster = || Raster::new(width, height, 4, Samples::U16(samples()));
        let expected = finish(&raster()?, source()?)?;
        assert_eq!(
            (expected.width(), expected.height()),
            turned_size(width, height, orientation)
        );
        // A band of one row, of a few, of a few with a short last one, and of more than the image.
        for band_pixels in [1, 13, 26, 39, 65, 1 << 20] {
            let label = format!("{orientation:?}, bands of {band_pixels} pixels");
            let mut whole = vec![f16::from_f32(-7.0); expected.pixels().len()];
            convert_pixels(Pixels::Whole(raster()?), &source()?, band_pixels, &mut whole)?;
            assert!(whole == expected.pixels(), "whole, {label}");
            let mut by_rows = vec![f16::from_f32(-7.0); expected.pixels().len()];
            let staged = Pixels::Rows {
                width,
                height,
                channels: 4,
                rows: Box::new(Rows::new(&Asked::default())),
            };
            convert_pixels(staged, &source()?, band_pixels, &mut by_rows)?;
            assert!(by_rows == expected.pixels(), "rows, {label}");
        }
    }
    Ok(())
}

/// The rows are asked for a band at a time: never more than a band holds, and all of them by the end.
#[test]
fn rows_are_read_a_band_at_a_time() -> TestResult {
    let (width, height) = SIZE;
    for orientation in [Orientation::NoTransforms, Orientation::Rotate90] {
        let source = plain_source("tiff", 16, false, None, orientation)?;
        let mut pixels = vec![f16::ZERO; samples().len()];
        let asked = Asked::default();
        let staged = Pixels::Rows {
            width,
            height,
            channels: 4,
            rows: Box::new(Rows::new(&asked)),
        };
        // Three rows a band: 39 pixels of 13 across.
        convert_pixels(staged, &source, 39, &mut pixels)?;
        assert_eq!(asked.get(), (3, samples().len()), "{orientation:?}");
    }
    Ok(())
}

/// A conversion that is no longer wanted stops before its next band: the codec is asked for no more rows.
#[test]
fn a_conversion_that_is_no_longer_wanted_stops_before_its_next_band() -> TestResult {
    let (width, height) = SIZE;
    for orientation in [Orientation::NoTransforms, Orientation::Rotate90] {
        let source = plain_source("tiff", 16, false, None, orientation)?;
        let mut pixels = vec![f16::ZERO; samples().len()];
        let asked = Asked::default();
        let staged = || Pixels::Rows {
            width,
            height,
            channels: 4,
            rows: Box::new(Rows::new(&asked)),
        };
        // Wanted before the work and before the first band of three rows, then no longer.
        let answers = Cell::new(0);
        let wanted = || {
            answers.set(answers.get() + 1);
            answers.get() <= 2
        };
        assert!(
            matches!(
                convert_pixels_while(staged(), &source, 39, &mut pixels, &wanted),
                Err(DecodeError::Stopped)
            ),
            "{orientation:?}"
        );
        assert_eq!(asked.get(), (3, 3 * 13 * 4), "one band was read, {orientation:?}");
        // Not wanted from the start: nothing is read.
        assert!(matches!(
            convert_pixels_while(staged(), &source, 39, &mut pixels, &|| false),
            Err(DecodeError::Stopped)
        ));
        assert_eq!(asked.get(), (3, 3 * 13 * 4), "{orientation:?}");
    }
    Ok(())
}

/// A source that runs out of rows fails the conversion with its error.
#[test]
fn rows_that_end_early_fail_the_conversion() -> TestResult {
    let (width, height) = SIZE;
    let source = plain_source("tiff", 16, false, None, Orientation::NoTransforms)?;
    let mut pixels = vec![f16::ZERO; samples().len() + 13 * 4];
    let staged = Pixels::Rows {
        width,
        height: height + 1,
        channels: 4,
        rows: Box::new(Rows::new(&Asked::default())),
    };
    assert!(matches!(
        convert_pixels(staged, &source, 39, &mut pixels),
        Err(DecodeError::Layout(_))
    ));
    Ok(())
}
