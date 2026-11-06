use decoded_image::f16;

use super::{preview_size, resize};

fn values(samples: &[f16]) -> Vec<f32> {
    samples.iter().map(|sample| sample.to_f32()).collect()
}

fn samples(values: &[f32]) -> Vec<f16> {
    values.iter().copied().map(f16::from_f32).collect()
}

#[test]
fn previews_keep_the_aspect_and_never_enlarge() {
    assert_eq!(preview_size(4080, 3072, 2048), (2048, 1542));
    assert_eq!(preview_size(3072, 4080, 2048), (1542, 2048));
    assert_eq!(preview_size(2048, 100, 2048), (2048, 100));
    assert_eq!(preview_size(100, 50, 2048), (100, 50));
    assert_eq!(preview_size(100_000, 1, 2048), (2048, 1), "never below one pixel");
}

#[test]
fn averaging_is_by_area_and_in_linear_light() {
    // Two white pixels and two black ones in one grey channel: 0.5 linear, not a gamma average.
    let reduced = resize(&samples(&[1.0, 0.0, 1.0, 0.0]), (2, 2), (1, 1), 1);
    assert!((values(&reduced)[0] - 0.5).abs() < 1e-3);
    // Three pixels into two: each output takes one and a half inputs.
    let reduced = resize(&samples(&[0.0, 0.6, 0.0]), (3, 1), (2, 1), 1);
    let reduced = values(&reduced);
    assert!((reduced[0] - 0.2).abs() < 1e-3, "{reduced:?}");
    assert!((reduced[1] - 0.2).abs() < 1e-3, "{reduced:?}");
}

#[test]
fn a_transparent_pixel_lends_no_colour() {
    let source = samples(&[4.0, 2.0, 1.0, 1.0, 9.0, 9.0, 9.0, 0.0]);
    let reduced = values(&resize(&source, (2, 1), (1, 1), 4));
    assert!((reduced[0] - 4.0).abs() < 1e-2, "{reduced:?}");
    assert!((reduced[1] - 2.0).abs() < 1e-2, "{reduced:?}");
    assert!((reduced[3] - 0.5).abs() < 1e-3, "{reduced:?}");
    let clear = resize(
        &samples(&[1.0, 1.0, 1.0, 0.0, 2.0, 2.0, 2.0, 0.0]),
        (2, 1),
        (1, 1),
        4,
    );
    assert!(
        values(&clear).iter().all(|value| value.abs() < 1e-6),
        "fully transparent stays clean"
    );
}

#[test]
fn highlights_and_negative_colours_survive() {
    let source = samples(&[30.0, -0.5, 0.0, 1.0, 30.0, -0.5, 0.0, 1.0]);
    let reduced = values(&resize(&source, (2, 1), (1, 1), 4));
    assert!(
        (reduced[0] - 30.0).abs() < 1e-1 && (reduced[1] + 0.5).abs() < 1e-3,
        "{reduced:?}"
    );
}

#[test]
fn encoded_gain_stays_in_range() {
    let source = samples(&[1.0; 9]);
    let reduced = values(&resize(&source, (3, 3), (2, 2), 1));
    assert!(
        reduced.iter().all(|value| (0.0..=1.0).contains(value)),
        "{reduced:?}"
    );
}

#[test]
fn an_image_that_fits_is_untouched() {
    let source = samples(&[0.1, 0.2, 0.3, 0.4]);
    assert_eq!(resize(&source, (1, 1), (1, 1), 4), source);
}
