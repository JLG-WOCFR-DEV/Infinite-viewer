//! v2 decoding contract (ADR 0035).
//!
//! A decoder answers two questions separately:
//!
//! - what the file declared ([`SourceEncoding`]: codec, bit depth, CICP or ICC, content peak), kept for provenance,
//!   cache keys and the UI ("10-bit PQ", "Display P3");
//! - the pixels in one working space ([`DecodedImage`]): straight-alpha RGBA f16, linear Rec.2020 (D65),
//!   unclamped, with 1.0 = 203 cd/m² (BT.2408). The renderer and the output pass never branch on the codec.
//!
//! An ISO 21496-1 gain map stays a separate image ([`GainMap`]) that the output pass applies for the current
//! display headroom, so cache entries never depend on a display. This crate has no codec dependency.

mod encoding;
mod error;
mod gain_map;
mod image;
mod samples;

pub use encoding::{AssumedColor, Chromaticities, ColorSignal, IccSummary, SourceEncoding};
pub use error::ContractError;
pub use gain_map::{GainMap, GainMapChannel, GainMapMetadata};
pub use half::f16;
pub use image::DecodedImage;
pub use samples::{SampleBuffer, SampleMemory};

/// Reference white of the working space, in cd/m² (BT.2408). Equal to
/// `atlas_color_core::transfer::REFERENCE_WHITE_NITS`, in the `f32` precision of `ColorDescription`.
pub const REFERENCE_WHITE_NITS: f32 = 203.0;
