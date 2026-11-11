//! v2 decoding conformance (phase 2 plan, lot P2.0).
//!
//! - [`fixtures`] builds small synthetic images from known linear values: 8 and 16-bit PNG (sRGB, Display P3 by
//!   ICC, Rec.2020 PQ and HLG by `cICP`), 16-bit `ProPhoto` and 32-bit float TIFF, half-float `OpenEXR` with
//!   `chromaticities`. Each carries the working-space value a correct decoder must produce for every patch.
//! - [`measure`] compares a decoded image with those values: ΔE2000 on SDR patches, relative luminance error on
//!   HDR patches, and the distinct levels kept along a gradient strip.
//! - [`reference`] reads the fixtures back at full precision; the harness reports it as a row that must be exact.
//! - [`color_managed`] converts the same samples from the file's own declarations with `color-management` (P2.1).
//! - [`WorkingImage::from_decoded`] measures the v2 decoders of `media-decode` (P2.2) on the same terms.
//!
//! The `v2-decode-conformance` binary runs the decoders over the fixtures and the real corpus
//! (`tests/v2-corpus/manifest.json`) and prints a JSON report. No photo and no local path enters this crate.

pub mod bench;
mod chart;
pub mod color_managed;
mod colour;
pub mod fixtures;
pub mod measure;
pub mod reference;
pub mod staged;

pub use chart::{HEIGHT, WIDTH};
pub use colour::{SampleType, SourcePrimaries, Transfer};
pub use fixtures::{Container, Declaration, Fixture, GENERATOR_VERSION, IccProfile};
pub use measure::{DELTA_E2000_MAX, FixtureMeasure, LUMINANCE_ERROR_MAX, WorkingImage, measure};

use thiserror::Error;

/// Errors of the generator, the reference reader and the measures.
#[derive(Debug, Error)]
pub enum FixtureError {
    #[error("signal {0} does not fit an integer sample")]
    SignalOutOfRange(f64),
    #[error("singular primaries matrix")]
    Matrix,
    #[error("ICC profile: {0}")]
    Icc(String),
    #[error("unsupported fixture layout: {0}")]
    Unsupported(String),
    #[error("decoded size {actual:?} differs from the fixture's {expected:?}")]
    Dimensions {
        expected: (u32, u32),
        actual: (u32, u32),
    },
    #[error("PNG encoding: {0}")]
    PngEncode(#[from] png::EncodingError),
    #[error("PNG decoding: {0}")]
    PngDecode(#[from] png::DecodingError),
    #[error("TIFF: {0}")]
    Tiff(#[from] tiff::TiffError),
    #[error("OpenEXR: {0}")]
    Exr(#[from] exr::error::Error),
    #[error("colour conversion: {0}")]
    Conversion(String),
}
