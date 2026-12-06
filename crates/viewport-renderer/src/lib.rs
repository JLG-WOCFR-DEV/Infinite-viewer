//! v2 renderer (lot A3): one decoded image, drawn into the viewport layer for the display it is on.
//!
//! - [`prepare`] turns a [`DecodedImage`](decoded_image::DecodedImage) into what the GPU takes: it applies the
//!   gain map for the display's headroom, reduces an image above the texture budget, and premultiplies alpha. It
//!   is plain CPU work for any thread, never the UI thread.
//! - [`ImagePass`] uploads the result as an `Rgba16Float` texture in linear Rec.2020 with its mipmaps, and draws
//!   it: 1.0 is the display's SDR white, values rise to the display's headroom, and brighter content is compressed
//!   by the BT.2390 EETF, never clipped hard (decision D19, as proposed). The peak is measured on the largest
//!   Rec.2020 component, which keeps the hue. The frame is encoded for the surface's colour space at the very
//!   end; colours outside an SDR surface's gamut are clipped there, which a later lot may soften.
//!
//! The image is fitted in the viewport ([`fit_rect`]) unless the camera places it
//! ([`ImagePass::set_placement`], lot A4). Tiles, and so a true 1:1 above the texture budget, belong to phase 3.
//!
//! This crate does not depend on GPUI.

#![recursion_limit = "256"]

mod image_pass;
mod prepare;

pub use image_pass::{
    ImagePass, ImageUploader, PhotoSurface, SceneTile, UPLOAD_BAND_BYTES, UploadedImage, fit_rect,
};
pub use prepare::{DEFAULT_MAX_PIXELS, Limits, PreparedImage, prepare};

use thiserror::Error;
use viewport_surface::wgpu;

/// Why an image could not be prepared for the GPU.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("the image cannot be reduced to the texture budget: {0}")]
    Reduce(#[from] preview_cache::CacheError),
    #[error("the texture budget holds no pixel")]
    EmptyBudget,
}

/// The shader's encoding for a surface colour space, shared with the calibration pattern.
#[must_use]
pub const fn output_mode(color_space: wgpu::SurfaceColorSpace) -> u32 {
    viewport_surface::shader_mode(color_space)
}
