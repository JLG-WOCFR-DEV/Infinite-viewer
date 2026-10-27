//! The synthetic chart every fixture draws: two rows of uniform patches and a grey gradient strip.
//!
//! ```text
//! x: 0          16          32    …    240        256
//!    ┌───────────┬───────────┬── … ──┬───────────┐ y 0
//!    │ grey 0    │ grey 1    │       │ grey 15   │      greys, then highlights for HDR and float charts
//!    ├───────────┼───────────┼── … ──┼───────────┤ y 16
//!    │ colour 0  │ colour 1  │       │ colour 15 │      primaries, secondaries, then range-specific colours
//!    ├───────────┴───────────┴── … ──┴───────────┤ y 32
//!    │ gradient: one step per column              │      counts the distinct levels a decoder keeps
//!    └────────────────────────────────────────────┘ y 48
//! ```
//!
//! Patch values are relative linear light in the fixture's own primaries.

use atlas_color_core::matrix::Rgb;

/// Patch edge in pixels.
pub const PATCH: u32 = 16;
/// Patches per row.
pub const COLUMNS: u32 = 16;
/// Chart width in pixels.
pub const WIDTH: u32 = PATCH * COLUMNS;
/// Chart height in pixels: two patch rows and the gradient strip.
pub const HEIGHT: u32 = PATCH * 3;
/// Rows of the gradient strip.
pub const GRADIENT_ROWS: std::ops::Range<u32> = PATCH * 2..HEIGHT;
/// Pixels skipped on each side of a patch before averaging, so filtering or chroma subsampling at patch borders
/// never counts.
pub const PATCH_MARGIN: u32 = 4;

/// The range a chart covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Range {
    /// [0, 1] relative linear.
    Sdr,
    /// [0, peak] relative linear, unsigned.
    Hdr { peak: f64 },
    /// Unbounded: highlights up to 100 and negative components (colours outside the source gamut).
    Float,
}

/// How the gradient strip is defined.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gradient {
    /// Signal from `start` to `end`, one step per column: integer formats.
    Signal { start: f64, end: f64 },
    /// Relative linear light from `start` to `end`: float formats.
    Linear { start: f64, end: f64 },
}

const SDR_GREYS: [f64; 16] = [
    0.0, 0.0002, 0.001, 0.003, 0.01, 0.02, 0.05, 0.1, 0.18, 0.25, 0.35, 0.5, 0.65, 0.8, 0.9, 1.0,
];
const LOW_GREYS: [f64; 8] = [0.0, 0.001, 0.01, 0.05, 0.18, 0.35, 0.65, 1.0];
const HUES: [Rgb; 6] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.0, 1.0, 1.0],
    [1.0, 0.0, 1.0],
    [1.0, 1.0, 0.0],
];

impl Range {
    /// The 32 patch values, row by row.
    #[must_use]
    pub fn patches(self) -> Vec<Rgb> {
        let greys: Vec<f64> = match self {
            Self::Sdr => SDR_GREYS.to_vec(),
            Self::Hdr { peak } => highlights(peak),
            Self::Float => highlights(100.0),
        };
        let extras: [Rgb; 4] = match self {
            // Skin, foliage, sky and a warm near-white.
            Self::Sdr => [
                [0.45, 0.3, 0.22],
                [0.1, 0.25, 0.05],
                [0.2, 0.35, 0.65],
                [0.95, 0.9, 0.85],
            ],
            // Saturated colours above reference white, then a bright neutral.
            Self::Hdr { .. } => [[2.0, 0.1, 0.1], [0.1, 2.0, 0.1], [0.1, 0.1, 2.0], [2.0, 2.0, 2.0]],
            // Negative components (outside the source gamut), a bright warm colour and skin.
            Self::Float => [
                [-0.05, 0.6, -0.02],
                [1.2, -0.1, 0.0],
                [8.0, 4.0, 1.0],
                [0.45, 0.3, 0.22],
            ],
        };
        let grey_patches = greys.into_iter().map(|v| [v; 3]);
        let full = HUES.into_iter();
        let dim = HUES.into_iter().map(|hue| hue.map(|c| c * 0.2));
        grey_patches.chain(full).chain(dim).chain(extras).collect()
    }

    /// The gradient strip definition. Integer charts span 5 % of the signal, so 8 bits keep about 13 levels and
    /// 16 bits keep all 256 columns.
    #[must_use]
    pub const fn gradient(self) -> Gradient {
        match self {
            Self::Sdr | Self::Hdr { .. } => Gradient::Signal {
                start: 0.40,
                end: 0.45,
            },
            Self::Float => Gradient::Linear {
                start: 0.18,
                end: 0.20,
            },
        }
    }
}

/// Eight low greys, then eight highlights spaced geometrically up to `peak`.
fn highlights(peak: f64) -> Vec<f64> {
    let high = (1..=8).map(|step| peak.powf(f64::from(step) / 8.0));
    LOW_GREYS.into_iter().chain(high).collect()
}

/// Top-left corner of patch `index`.
#[must_use]
pub const fn patch_origin(index: u32) -> (u32, u32) {
    ((index % COLUMNS) * PATCH, (index / COLUMNS) * PATCH)
}
