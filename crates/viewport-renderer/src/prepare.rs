//! CPU preparation of an image for the GPU: gain map, texture budget, premultiplied alpha.

use decoded_image::{DecodedImage, f16};
use preview_cache::{preview, preview_size};
use viewport_surface::wgpu;

use crate::RenderError;

/// Decision pending with the phase 3 memory budget: 64 MP is 512 MiB of `Rgba16Float`, plus a third for mipmaps.
pub const DEFAULT_MAX_PIXELS: u64 = 64_000_000;

/// What a texture may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_pixels: u64,
    /// The device's largest texture side.
    pub max_edge: u32,
}

impl Limits {
    /// The default pixel budget within what `device` can allocate.
    #[must_use]
    pub fn of_device(device: &wgpu::Device) -> Self {
        Self {
            max_pixels: DEFAULT_MAX_PIXELS,
            max_edge: device.limits().max_texture_dimension_2d,
        }
    }

    /// The size an image of `width` × `height` is uploaded at: its own when it fits, otherwise the largest
    /// reduction of the same shape that does. `None` when the limits hold no pixel.
    #[must_use]
    pub fn fitted(self, width: u32, height: u32) -> Option<(u32, u32)> {
        if self.max_pixels == 0 || self.max_edge == 0 {
            return None;
        }
        let pixels = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
        let longest = width.max(height);
        let mut edge = longest.min(self.max_edge);
        let mut size = preview_size(width, height, edge);
        if pixels(size) > self.max_pixels {
            #[allow(
                clippy::cast_precision_loss,
                reason = "an estimate, corrected by the loop below"
            )]
            let scale = (self.max_pixels as f64 / pixels((width, height)) as f64).sqrt();
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "between 0 and the longest edge"
            )]
            let estimate = (f64::from(longest) * scale).floor() as u32;
            edge = estimate.clamp(1, edge);
            size = preview_size(width, height, edge);
            // Rounding the short side may leave a few pixels too many.
            while pixels(size) > self.max_pixels && edge > 1 {
                edge -= 1;
                size = preview_size(width, height, edge);
            }
        }
        (pixels(size) <= self.max_pixels).then_some(size)
    }
}

/// An image ready for upload: premultiplied RGBA f16 in linear Rec.2020, little-endian bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedImage {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
    source_size: (u32, u32),
    source_peak: f32,
    display_headroom: f32,
    follows_headroom: bool,
}

impl PreparedImage {
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Premultiplied RGBA f16, little-endian, row-major.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The decoded image's size, before any reduction.
    #[must_use]
    pub const fn source_size(&self) -> (u32, u32) {
        self.source_size
    }

    /// Whether the image was reduced to fit the texture budget.
    #[must_use]
    pub fn is_reduced(&self) -> bool {
        (self.width, self.height) != self.source_size
    }

    /// The brightest value the pixels promise, relative to reference white, at least 1.0. The output pass
    /// compresses from this peak to the display's.
    #[must_use]
    pub const fn source_peak(&self) -> f32 {
        self.source_peak
    }

    /// The display headroom the image was prepared for.
    #[must_use]
    pub const fn display_headroom(&self) -> f32 {
        self.display_headroom
    }

    /// Whether the pixels depend on the display headroom (a gain map was applied): the image must then be
    /// prepared again when the headroom changes.
    #[must_use]
    pub const fn follows_headroom(&self) -> bool {
        self.follows_headroom
    }
}

/// Prepares `image` for a display of `display_headroom` (peak over SDR white, at least 1.0) within `limits`.
///
/// # Errors
///
/// Returns a [`RenderError`] when the limits hold no pixel or the reduction breaks the decoding contract.
pub fn prepare(
    image: &DecodedImage,
    display_headroom: f32,
    limits: Limits,
) -> Result<PreparedImage, RenderError> {
    let source_size = (image.width(), image.height());
    let fitted = limits
        .fitted(image.width(), image.height())
        .ok_or(RenderError::EmptyBudget)?;
    let reduced = if fitted == source_size {
        None
    } else {
        Some(preview(image, fitted.0.max(fitted.1))?)
    };
    let image = reduced.as_ref().unwrap_or(image);
    let headroom = if display_headroom.is_finite() {
        display_headroom.max(1.0)
    } else {
        1.0
    };
    // The map takes the display headroom in stops. With it applied, the pixels already fit the display.
    let applied = image.with_gain_map_applied(f64::from(headroom).log2());
    let source_peak = if applied.is_some() {
        headroom
    } else {
        image.working().hdr_headroom.map_or(1.0, |peak| peak.max(1.0))
    };
    let pixels = applied.as_deref().unwrap_or_else(|| image.pixels());
    Ok(PreparedImage {
        width: image.width(),
        height: image.height(),
        bytes: premultiplied_bytes(pixels),
        source_size,
        source_peak,
        display_headroom: headroom,
        follows_headroom: applied.is_some(),
    })
}

/// Straight-alpha RGBA f16 as premultiplied little-endian bytes, so that filtering and mipmaps never lend a
/// transparent pixel's colour to its neighbours.
fn premultiplied_bytes(pixels: &[f16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(pixels.len() * 2);
    for rgba in pixels.chunks_exact(4) {
        let alpha = rgba[3].to_f32();
        if alpha >= 1.0 {
            for sample in &rgba[..3] {
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
            bytes.extend_from_slice(&f16::ONE.to_le_bytes());
        } else {
            let alpha = if alpha.is_finite() { alpha.max(0.0) } else { 0.0 };
            for sample in &rgba[..3] {
                bytes.extend_from_slice(&f16::from_f32(sample.to_f32() * alpha).to_le_bytes());
            }
            bytes.extend_from_slice(&f16::from_f32(alpha).to_le_bytes());
        }
    }
    bytes
}
