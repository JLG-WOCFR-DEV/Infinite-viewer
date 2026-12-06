//! CPU preparation of an image for the GPU: gain map, texture budget, premultiplied alpha.

use std::sync::Arc;

use atlas_color_core::matrix::Mat3;
use atlas_color_core::primaries::{Primaries, conversion};
use decoded_image::{DecodedImage, GainMap, f16};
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

/// The samples of a prepared image.
#[derive(Clone, Debug)]
enum Pixels {
    /// The samples of the decoded image, or of its reduction to the texture budget, read where they are. An
    /// opaque pixel is its own premultiplied form, so an opaque image with no gain map is uploaded as it is:
    /// nothing is copied (the app memory lot).
    Image(Arc<DecodedImage>),
    /// Samples made for the GPU: a gain map applied, a reduction, or alpha multiplied in.
    Made(Vec<f16>),
}

impl Pixels {
    /// The samples of an image that has no gain map to apply: its own when it is opaque, a premultiplied copy
    /// otherwise.
    fn of_image(image: Arc<DecodedImage>) -> Self {
        if is_opaque(image.pixels()) {
            Self::Image(image)
        } else {
            Self::Made(premultiplied(image.pixels().to_vec()))
        }
    }
}

/// ISO 21496-1 gain map parameters laid out for the fragment shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GainMapGpuParams {
    /// Rec.2020 linear -> application primaries (columns padded to 16 bytes for WGSL `mat3x3`).
    pub to_app: [[f32; 4]; 3],
    /// Application primaries -> Rec.2020 linear (columns padded to 16 bytes for WGSL `mat3x3`).
    pub from_app: [[f32; 4]; 3],
    /// `.xyz` = per-channel `gain_min`, `.w` = `base_hdr_headroom` (log2).
    pub gain_min: [f32; 4],
    /// `.xyz` = per-channel `gain_max`, `.w` = `alternate_hdr_headroom` (log2).
    pub gain_max: [f32; 4],
    /// `.xyz` = per-channel `1.0 / gamma`, `.w` = `1.0` when active, `0.0` when absent.
    pub inv_gamma: [f32; 4],
    /// `.xyz` = per-channel `base_offset`, `.w` = `0.0`.
    pub base_offset: [f32; 4],
    /// `.xyz` = per-channel `alternate_offset`, `.w` = `0.0`.
    pub alternate_offset: [f32; 4],
}

impl Default for GainMapGpuParams {
    fn default() -> Self {
        Self::inactive()
    }
}

impl GainMapGpuParams {
    pub(crate) const fn inactive() -> Self {
        Self {
            to_app: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
            from_app: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]],
            gain_min: [0.0; 4],
            gain_max: [0.0; 4],
            inv_gamma: [1.0, 1.0, 1.0, 0.0],
            base_offset: [0.0; 4],
            alternate_offset: [0.0; 4],
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "gain map matrices and metadata are small finite scalars; f32 holds them for the GPU"
    )]
    fn from_gain_map(map: &GainMap) -> Self {
        let cols = |m: &Mat3| -> [[f32; 4]; 3] {
            std::array::from_fn(|col| [m[0][col] as f32, m[1][col] as f32, m[2][col] as f32, 0.0])
        };
        let to_app = conversion(Primaries::Rec2020, map.application_primaries());
        let from_app = conversion(map.application_primaries(), Primaries::Rec2020);
        let meta = map.metadata();
        let ch = |i: usize| {
            let channels = meta.channels();
            if channels.len() == 1 {
                channels[0]
            } else {
                channels[i]
            }
        };
        let (c0, c1, c2) = (ch(0), ch(1), ch(2));
        Self {
            to_app: cols(&to_app),
            from_app: cols(&from_app),
            gain_min: [
                c0.gain_min() as f32,
                c1.gain_min() as f32,
                c2.gain_min() as f32,
                meta.base_hdr_headroom() as f32,
            ],
            gain_max: [
                c0.gain_max() as f32,
                c1.gain_max() as f32,
                c2.gain_max() as f32,
                meta.alternate_hdr_headroom() as f32,
            ],
            inv_gamma: [
                (1.0 / c0.gamma()) as f32,
                (1.0 / c1.gamma()) as f32,
                (1.0 / c2.gamma()) as f32,
                1.0,
            ],
            base_offset: [
                c0.base_offset() as f32,
                c1.base_offset() as f32,
                c2.base_offset() as f32,
                0.0,
            ],
            alternate_offset: [
                c0.alternate_offset() as f32,
                c1.alternate_offset() as f32,
                c2.alternate_offset() as f32,
                0.0,
            ],
        }
    }
}

/// A gain map texture packed as RGBA f16 for the GPU alongside its ISO 21496-1 parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedGainMap {
    pub width: u32,
    pub height: u32,
    pixels: Vec<f16>,
    pub params: GainMapGpuParams,
}

impl PreparedGainMap {
    fn from_gain_map(map: &GainMap) -> Self {
        let count = (map.width() as usize) * (map.height() as usize);
        let mut pixels = Vec::with_capacity(count * 4);
        if map.channels() == 1 {
            for &sample in map.samples() {
                pixels.extend_from_slice(&[sample, sample, sample, f16::ONE]);
            }
        } else {
            for rgb in map.samples().as_chunks::<3>().0 {
                pixels.extend_from_slice(&[rgb[0], rgb[1], rgb[2], f16::ONE]);
            }
        }
        Self {
            width: map.width(),
            height: map.height(),
            pixels,
            params: GainMapGpuParams::from_gain_map(map),
        }
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.pixels)
    }
}

/// An image ready for upload: premultiplied RGBA f16 in linear Rec.2020, with an optional GPU gain map.
#[derive(Clone, Debug)]
pub struct PreparedImage {
    width: u32,
    height: u32,
    pixels: Pixels,
    gain_map: Option<PreparedGainMap>,
    source_size: (u32, u32),
    source_peak: f32,
    display_headroom: f32,
    follows_headroom: bool,
}

impl PartialEq for PreparedImage {
    /// Two prepared images are the same when the GPU gets the same from both, wherever their samples live.
    fn eq(&self, other: &Self) -> bool {
        (self.width, self.height, self.source_size, self.follows_headroom)
            == (
                other.width,
                other.height,
                other.source_size,
                other.follows_headroom,
            )
            && self.source_peak.to_bits() == other.source_peak.to_bits()
            && self.display_headroom.to_bits() == other.display_headroom.to_bits()
            && self.bytes() == other.bytes()
            && self.gain_map == other.gain_map
    }
}

impl PreparedImage {
    /// Most populated RGB bin of a small linear HDR preview. Keep its actual premultiplied samples.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bounded, quantized linear channels"
    )]
    pub fn dominant_swatch(mut self) -> Self {
        let mut bins = [(0_u32, [0.0_f32; 4]); 512];
        for p in bytemuck::cast_slice::<u8, f16>(self.bytes()).as_chunks::<4>().0 {
            let mut key = 0;
            for c in &p[..3] {
                let v = c.to_f32().max(0.0);
                key = key * 8 + (8.0 * v / (1.0 + v)).clamp(0.0, 7.0) as usize;
            }
            let bin = &mut bins[key];
            bin.0 += 1;
            for (sum, c) in bin.1.iter_mut().zip(p) {
                *sum += c.to_f32();
            }
        }
        let (n, sums) = bins.into_iter().max_by_key(|b| b.0).unwrap_or_default();
        #[allow(
            clippy::cast_precision_loss,
            reason = "swatches are computed from small thumbnails"
        )]
        let color = sums.map(|v| f16::from_f32(v / n.max(1) as f32));
        self.width = 1;
        self.height = 1;
        self.pixels = Pixels::Made(color.to_vec());
        self.gain_map = None;
        self
    }

    pub(crate) const fn gain_map(&self) -> Option<&PreparedGainMap> {
        self.gain_map.as_ref()
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Premultiplied RGBA f16, row-major, in the machine's byte order, which is the GPU's.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        bytemuck::cast_slice(match &self.pixels {
            Pixels::Image(image) => image.pixels(),
            Pixels::Made(samples) => samples,
        })
    }

    /// Whether the samples are read where the image holds them, without a copy made for the GPU.
    #[must_use]
    pub const fn borrows_the_image(&self) -> bool {
        matches!(self.pixels, Pixels::Image(_))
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
    image: &Arc<DecodedImage>,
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
    let shown: &DecodedImage = reduced.as_ref().unwrap_or(image);
    let headroom = if display_headroom.is_finite() {
        display_headroom.max(1.0)
    } else {
        1.0
    };
    let gain_map = shown.gain_map().map(PreparedGainMap::from_gain_map);
    let follows_headroom = gain_map.is_some();
    let source_peak = if follows_headroom {
        headroom
    } else {
        shown.working().hdr_headroom.map_or(1.0, |peak| peak.max(1.0))
    };
    let (width, height) = (shown.width(), shown.height());
    let pixels = Pixels::of_image(reduced.map_or_else(|| Arc::clone(image), Arc::new));
    Ok(PreparedImage {
        width,
        height,
        pixels,
        gain_map,
        source_size,
        source_peak,
        display_headroom: headroom,
        follows_headroom,
    })
}

/// Whether every pixel's alpha is exactly 1: the straight-alpha samples are then the premultiplied ones.
fn is_opaque(pixels: &[f16]) -> bool {
    pixels.as_chunks::<4>().0.iter().all(|rgba| rgba[3] == f16::ONE)
}

/// Straight-alpha RGBA f16 with alpha multiplied in, in place, so that filtering and mipmaps never lend a
/// transparent pixel's colour to its neighbours. An alpha of 1 or more is 1; one that is not finite is 0.
fn premultiplied(mut pixels: Vec<f16>) -> Vec<f16> {
    for rgba in pixels.as_chunks_mut::<4>().0 {
        let alpha = rgba[3].to_f32();
        if alpha >= 1.0 {
            rgba[3] = f16::ONE;
        } else {
            let alpha = if alpha.is_finite() { alpha.max(0.0) } else { 0.0 };
            for sample in &mut rgba[..3] {
                *sample = f16::from_f32(sample.to_f32() * alpha);
            }
            rgba[3] = f16::from_f32(alpha);
        }
    }
    pixels
}
