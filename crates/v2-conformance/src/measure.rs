//! Comparing a decoded image with a fixture's expectations (phase 2 exit criterion 3).

use std::collections::BTreeSet;

use atlas_color_core::lab::{delta_e2000, lab_from_linear};
use atlas_color_core::matrix::Rgb;
use atlas_color_core::primaries::Primaries;
use serde::Serialize;

use crate::FixtureError;
use crate::chart::{GRADIENT_ROWS, PATCH, PATCH_MARGIN};
use crate::fixtures::Fixture;

/// Largest ΔE2000 allowed on an SDR patch (exit criterion 3).
pub const DELTA_E2000_MAX: f64 = 1.0;
/// Largest relative luminance error allowed on an HDR patch (exit criterion 3).
pub const LUMINANCE_ERROR_MAX: f64 = 0.01;

/// A decoded image in the working space: linear Rec.2020 (D65), 1.0 = 203 cd/m², row-major RGB.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkingImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<Rgb>,
}

impl WorkingImage {
    fn pixel(&self, x: u32, y: u32) -> Rgb {
        self.pixels[(y * self.width + x) as usize]
    }

    /// The RGB of a v2 [`DecodedImage`](decoded_image::DecodedImage), widened from f16; alpha is dropped.
    #[must_use]
    pub fn from_decoded(image: &decoded_image::DecodedImage) -> Self {
        let pixels = image
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|rgba| [rgba[0], rgba[1], rgba[2]].map(|v| f64::from(v.to_f32())))
            .collect();
        Self {
            width: image.width(),
            height: image.height(),
            pixels,
        }
    }
}

/// One patch: expected and decoded values, and the error measure for its range.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchMeasure {
    pub index: u32,
    pub hdr: bool,
    pub expected: Rgb,
    pub decoded: Rgb,
    /// SDR patches only.
    pub delta_e2000: Option<f64>,
    /// HDR patches only: |decoded − expected| / expected, on Rec.2020 luminance.
    pub luminance_error: Option<f64>,
}

/// The measures of one decoded fixture, and whether they meet exit criterion 3.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FixtureMeasure {
    pub max_delta_e2000: f64,
    pub mean_delta_e2000: f64,
    /// `None` when the fixture has no HDR patch.
    pub max_luminance_error: Option<f64>,
    pub gradient_levels: usize,
    pub gradient_levels_expected: usize,
    /// What f16 can hold of the expected levels: the bar for a decoder writing the working format.
    pub gradient_levels_f16: usize,
    pub passes_delta_e2000: bool,
    pub passes_luminance: Option<bool>,
    pub keeps_gradient_levels: bool,
    pub patches: Vec<PatchMeasure>,
}

#[allow(clippy::cast_precision_loss, reason = "patch areas and counts are tiny")]
fn mean(values: impl Iterator<Item = Rgb>) -> Rgb {
    let (sum, count) = values.fold(([0.0; 3], 0_u32), |(sum, count), v| {
        ([sum[0] + v[0], sum[1] + v[1], sum[2] + v[2]], count + 1)
    });
    sum.map(|s| s / f64::from(count.max(1)))
}

/// Measures `decoded` against `fixture`.
///
/// # Errors
///
/// Returns [`FixtureError::Dimensions`] when the decoded size differs from the fixture's.
#[allow(clippy::cast_precision_loss, reason = "patch counts are tiny")]
pub fn measure(fixture: &Fixture, decoded: &WorkingImage) -> Result<FixtureMeasure, FixtureError> {
    if (decoded.width, decoded.height) != (fixture.width, fixture.height)
        || decoded.pixels.len() != (decoded.width * decoded.height) as usize
    {
        return Err(FixtureError::Dimensions {
            expected: (fixture.width, fixture.height),
            actual: (decoded.width, decoded.height),
        });
    }
    let inner = PATCH_MARGIN..PATCH - PATCH_MARGIN;
    let patches: Vec<PatchMeasure> = fixture
        .patches
        .iter()
        .map(|patch| {
            let values = inner
                .clone()
                .flat_map(|dy| inner.clone().map(move |dx| (dx, dy)))
                .map(|(dx, dy)| decoded.pixel(patch.x + dx, patch.y + dy));
            let value = mean(values);
            let (delta_e2000, luminance_error) = if patch.hdr {
                let expected = Primaries::Rec2020.luminance(patch.working);
                let actual = Primaries::Rec2020.luminance(value);
                (None, Some((actual - expected).abs() / expected))
            } else {
                let lab = |rgb| lab_from_linear(Primaries::Rec2020, rgb);
                (Some(delta_e2000(lab(patch.working), lab(value))), None)
            };
            PatchMeasure {
                index: patch.index,
                hdr: patch.hdr,
                expected: patch.working,
                decoded: value,
                delta_e2000,
                luminance_error,
            }
        })
        .collect();
    let delta_es: Vec<f64> = patches.iter().filter_map(|p| p.delta_e2000).collect();
    let max_delta_e2000 = delta_es.iter().copied().fold(0.0, f64::max);
    let mean_delta_e2000 = delta_es.iter().sum::<f64>() / delta_es.len().max(1) as f64;
    let max_luminance_error = patches.iter().filter_map(|p| p.luminance_error).reduce(f64::max);
    let row = u32::midpoint(GRADIENT_ROWS.start, GRADIENT_ROWS.end);
    let levels: BTreeSet<u64> = (0..decoded.width)
        .map(|x| decoded.pixel(x, row)[1].to_bits())
        .collect();
    Ok(FixtureMeasure {
        max_delta_e2000,
        mean_delta_e2000,
        max_luminance_error,
        gradient_levels: levels.len(),
        gradient_levels_expected: fixture.gradient_levels,
        gradient_levels_f16: fixture.gradient_levels_f16,
        passes_delta_e2000: max_delta_e2000 < DELTA_E2000_MAX,
        passes_luminance: max_luminance_error.map(|e| e < LUMINANCE_ERROR_MAX),
        // Losing levels to the f16 working format is not a decoder loss; losing more is.
        keeps_gradient_levels: levels.len() >= fixture.gradient_levels.min(fixture.gradient_levels_f16),
        patches,
    })
}
