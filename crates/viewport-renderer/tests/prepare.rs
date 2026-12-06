//! Preparation without a GPU: the texture budget, the fit in the viewport, and premultiplied alpha.

use std::error::Error;
use std::sync::Arc;

use decoded_image::{AssumedColor, ColorSignal, DecodedImage, SourceEncoding, f16};
use viewport_renderer::{Limits, RenderError, fit_rect, prepare};

type TestResult = Result<(), Box<dyn Error>>;

fn image(width: u32, height: u32, pixel: [f32; 4], peak: f32) -> Result<Arc<DecodedImage>, Box<dyn Error>> {
    let samples: Vec<f16> = (0..width * height)
        .flat_map(|_| pixel)
        .map(f16::from_f32)
        .collect();
    let source = SourceEncoding::new(
        "test",
        16,
        true,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    Ok(Arc::new(DecodedImage::new(
        width,
        height,
        samples,
        source,
        DecodedImage::working_description(peak)?,
        None,
    )?))
}

fn samples(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f16::from_le_bytes(*pair).to_f32())
        .collect()
}

#[test]
fn an_image_within_the_budget_keeps_its_size_and_its_peak() -> TestResult {
    let limits = Limits {
        max_pixels: 80_000,
        max_edge: 400,
    };
    let prepared = prepare(&image(400, 200, [0.5, 2.0, 0.25, 1.0], 3.0)?, 2.0, limits)?;
    assert_eq!((prepared.width(), prepared.height()), (400, 200));
    assert!(!prepared.is_reduced());
    assert_eq!(prepared.source_size(), (400, 200));
    assert!((prepared.source_peak() - 3.0).abs() < f32::EPSILON);
    assert!(
        !prepared.follows_headroom(),
        "no gain map: the pixels do not depend on the display"
    );
    assert_eq!(prepared.bytes().len(), 400 * 200 * 8);
    assert_eq!(&samples(prepared.bytes())[..4], &[0.5, 2.0, 0.25, 1.0]);
    Ok(())
}

/// The app memory lot: an opaque image is its own premultiplied form, and is uploaded from where it is. Only
/// an image with some transparency, or an alpha above 1, is copied to be premultiplied.
#[test]
fn an_opaque_image_is_read_where_it_is_and_a_translucent_one_is_copied() -> TestResult {
    let limits = Limits {
        max_pixels: 80_000,
        max_edge: 400,
    };
    let opaque = image(40, 20, [0.5, 2.0, 0.25, 1.0], 3.0)?;
    let prepared = prepare(&opaque, 1.0, limits)?;
    assert!(prepared.borrows_the_image());
    assert_eq!(
        prepared.bytes().as_ptr(),
        opaque.pixels().as_ptr().cast::<u8>(),
        "the very samples of the image, not a copy of them"
    );
    assert_eq!(
        samples(prepared.bytes()),
        opaque.pixels().iter().map(|s| s.to_f32()).collect::<Vec<_>>()
    );
    // Reduced to the budget, the reduction is read where it is too.
    let reduced = prepare(
        &opaque,
        1.0,
        Limits {
            max_pixels: 200,
            max_edge: 400,
        },
    )?;
    assert!(reduced.is_reduced() && reduced.borrows_the_image());
    assert!(
        samples(reduced.bytes())
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel.map(f32::to_bits) == [0.5_f32, 2.0, 0.25, 1.0].map(f32::to_bits))
    );
    // One translucent pixel is enough for a copy, in which every pixel is premultiplied.
    let mut pixels = opaque.pixels().to_vec();
    pixels[4 * 7 + 3] = f16::from_f32(0.5);
    let translucent = Arc::new(DecodedImage::new(
        40,
        20,
        pixels,
        opaque.source().clone(),
        *opaque.working(),
        None,
    )?);
    let prepared = prepare(&translucent, 1.0, limits)?;
    assert!(!prepared.borrows_the_image());
    let made = samples(prepared.bytes());
    assert_eq!(&made[4 * 7..4 * 8], &[0.25, 1.0, 0.125, 0.5]);
    assert_eq!(&made[..4], &[0.5, 2.0, 0.25, 1.0]);
    // An alpha above 1 is not opaque as stored: it is brought back to 1, as before the lot.
    let over = prepare(&image(2, 2, [0.5, 0.25, 2.0, 1.5], 2.0)?, 1.0, limits)?;
    assert!(!over.borrows_the_image());
    assert_eq!(&samples(over.bytes())[..4], &[0.5, 0.25, 2.0, 1.0]);
    // Wherever the samples live, two prepared images of the same pixels are the same.
    assert_eq!(prepare(&opaque, 1.0, limits)?, prepare(&opaque, 1.0, limits)?);
    assert_ne!(
        prepare(&opaque, 1.0, limits)?,
        prepare(&translucent, 1.0, limits)?
    );
    Ok(())
}

#[test]
fn an_image_above_the_pixel_budget_is_reduced_in_proportion() -> TestResult {
    let source = image(400, 200, [0.5, 0.5, 0.5, 1.0], 1.0)?;
    let limits = Limits {
        max_pixels: 10_000,
        max_edge: 16_384,
    };
    let prepared = prepare(&source, 1.0, limits)?;
    let (width, height) = (prepared.width(), prepared.height());
    assert!(
        u64::from(width) * u64::from(height) <= 10_000,
        "{width} × {height}"
    );
    assert!(
        width > 130 && width == height * 2,
        "the largest size of the same shape: {width} × {height}"
    );
    assert!(prepared.is_reduced());
    assert_eq!(prepared.source_size(), (400, 200));
    Ok(())
}

#[test]
fn the_longest_side_never_exceeds_what_the_device_allocates() -> TestResult {
    let limits = Limits {
        max_pixels: u64::MAX,
        max_edge: 64,
    };
    assert_eq!(limits.fitted(400, 200), Some((64, 32)));
    assert_eq!(limits.fitted(10, 300), Some((2, 64)));
    assert_eq!(limits.fitted(64, 64), Some((64, 64)));
    let prepared = prepare(&image(400, 200, [0.5, 0.5, 0.5, 1.0], 1.0)?, 1.0, limits)?;
    assert_eq!((prepared.width(), prepared.height()), (64, 32));
    Ok(())
}

#[test]
fn limits_that_hold_no_pixel_are_refused() -> TestResult {
    let source = image(4, 4, [0.5, 0.5, 0.5, 1.0], 1.0)?;
    for limits in [
        Limits {
            max_pixels: 0,
            max_edge: 64,
        },
        Limits {
            max_pixels: 64,
            max_edge: 0,
        },
    ] {
        assert_eq!(limits.fitted(4, 4), None);
        assert!(matches!(
            prepare(&source, 1.0, limits),
            Err(RenderError::EmptyBudget)
        ));
    }
    Ok(())
}

#[test]
fn alpha_is_premultiplied_and_a_bad_headroom_is_an_sdr_display() -> TestResult {
    let limits = Limits {
        max_pixels: 64,
        max_edge: 64,
    };
    let half = prepare(&image(2, 2, [0.5, 0.25, 2.0, 0.5], 2.0)?, f32::NAN, limits)?;
    assert_eq!(&samples(half.bytes())[..4], &[0.25, 0.125, 1.0, 0.5]);
    assert!((half.display_headroom() - 1.0).abs() < f32::EPSILON);
    let clear = prepare(&image(2, 2, [9.0, 9.0, 9.0, 0.0], 1.0)?, 0.25, limits)?;
    assert_eq!(&samples(clear.bytes())[..4], &[0.0; 4]);
    assert!((clear.display_headroom() - 1.0).abs() < f32::EPSILON);
    Ok(())
}

#[test]
fn the_image_is_fitted_whole_centred_and_never_enlarged() {
    // Smaller than the target: its own size, centred.
    assert_eq!(fit_rect((4, 2), (8, 6)), [2, 2, 4, 2]);
    // Wider than the target: the width decides.
    assert_eq!(fit_rect((400, 100), (200, 200)), [0, 75, 200, 50]);
    // Taller than the target: the height decides.
    assert_eq!(fit_rect((100, 400), (200, 200)), [75, 0, 50, 200]);
    // An extreme shape still shows one pixel.
    assert_eq!(fit_rect((10_000, 1), (100, 100)), [0, 49, 100, 1]);
    assert_eq!(fit_rect((0, 4), (8, 8)), [0; 4]);
    assert_eq!(fit_rect((4, 4), (0, 8)), [0; 4]);
}

#[test]
fn overview_swatch_keeps_the_dominant_hdr_bin() -> TestResult {
    let bright = [4.0, 0.5, 0.125, 1.0];
    let other = [0.0, 0.0, 0.0, 1.0];
    let data: Vec<f16> = [other, bright, bright]
        .into_iter()
        .flatten()
        .map(f16::from_f32)
        .collect();
    let source = SourceEncoding::new(
        "swatch",
        16,
        true,
        ColorSignal::Assumed(AssumedColor::SrgbDefault),
        None,
    )?;
    let image = DecodedImage::new(3, 1, data, source, DecodedImage::working_description(4.0)?, None)?;
    let swatch = prepare(
        &Arc::new(image),
        4.0,
        Limits {
            max_pixels: 3,
            max_edge: 3,
        },
    )?
    .dominant_swatch();
    assert_eq!((swatch.width(), swatch.height()), (1, 1));
    assert_eq!(samples(swatch.bytes()), bright);
    Ok(())
}
