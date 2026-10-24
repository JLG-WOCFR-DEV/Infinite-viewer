//! Proposed decode contract for the future `media` crate (see REPORT.md §4).
//!
//! A decoder answers two questions separately:
//! - what the file *said* (`SourceEncoding`: CICP / ICC / bit depth / content light), kept for
//!   provenance, cache keys and UI ("10-bit PQ", "Display P3");
//! - the pixels in one canonical working space (`working`), described with
//!   `atlas_color_core::ColorDescription` so renderer and output transforms never branch on codec.

use atlas_color_core::{ColorDescription, ColorPrimaries, DynamicRange, PixelFormat, TransferFunction};
use half::f16;

use crate::color::REFERENCE_WHITE_NITS;
use crate::gainmap::GainMap;

/// How colour was signalled in the source file.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum ColorSignal {
    /// H.273 code points (AVIF `nclx`, PNG `cICP`, HEIF `nclx`, JXL enum colour encoding).
    Cicp { primaries: u8, transfer: u8, matrix: u8, full_range: bool },
    /// Embedded ICC profile (only its length and hash are kept, never the bytes in artifacts).
    Icc { bytes: usize, blake3_prefix: String, matrix_shaper: bool },
    /// Nothing signalled; the decoder applied the format's default (sRGB, or linear Rec.709 for EXR).
    Assumed { reason: &'static str },
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceEncoding {
    pub codec: &'static str,
    pub bits_per_sample: u8,
    pub float_samples: bool,
    pub signal: ColorSignal,
    /// MaxCLL / mDCV peak when present, cd/m².
    pub content_peak_nits: Option<f32>,
}

/// One decoded still image in the canonical working space.
///
/// `pixels` is straight-alpha RGBA, linear Rec.2020 (D65), 1.0 = SDR reference white (203 cd/m²),
/// unclamped: values above 1.0 are highlights, negative values are only produced by rounding.
#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<f16>,
    pub source: SourceEncoding,
    pub working: ColorDescription,
    /// Present when the file carries an ISO 21496-1 gain map. `pixels` then holds the *base*
    /// rendition; the renderer (or `gainmap::apply`) produces the alternate for a display headroom.
    pub gain_map: Option<GainMap>,
}

impl DecodedImage {
    pub const PIXEL_FORMAT: PixelFormat = PixelFormat::Rgba16Float;

    #[must_use]
    pub fn working_description(peak_relative: f32) -> ColorDescription {
        let hdr = peak_relative > 1.0 + 1e-3;
        ColorDescription {
            primaries: ColorPrimaries::Rec2020,
            transfer: TransferFunction::Linear,
            dynamic_range: if hdr { DynamicRange::Hdr } else { DynamicRange::Sdr },
            reference_white_nits: Some(REFERENCE_WHITE_NITS as f32),
            maximum_luminance_nits: Some(REFERENCE_WHITE_NITS as f32 * peak_relative.max(1.0)),
            hdr_headroom: Some(peak_relative.max(1.0)),
        }
    }

    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.pixels.len() * 2
    }

    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [f64; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.pixels[i].to_f64(),
            self.pixels[i + 1].to_f64(),
            self.pixels[i + 2].to_f64(),
            self.pixels[i + 3].to_f64(),
        ]
    }
}
