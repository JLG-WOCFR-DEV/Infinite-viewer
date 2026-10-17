use super::{FONT_SIZE, LINE_HEIGHT, TEXT_PADDING, TextError, TextTile, TextTileRequest};
use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, SwashCache, SwashContent, SwashImage, Wrap};

/// Own on a background worker. System-font discovery and shaping may perform blocking I/O.
/// Pixel output is bounded; installed-font metadata and font-library working memory are separate.
pub struct TextRasterizer {
    fonts: FontSystem,
}
impl Default for TextRasterizer {
    fn default() -> Self {
        Self::new()
    }
}
impl TextRasterizer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
        }
    }

    /// Rasterize one clipped tile, retaining no glyph-image or outline cache between requests.
    /// # Errors
    /// Invalid input, cancellation, missing raster data or an unsupported glyph bitmap.
    pub fn rasterize(
        &mut self,
        request: &TextTileRequest,
        cancelled: impl Fn() -> bool,
    ) -> Result<TextTile, TextError> {
        request.validate()?;
        if cancelled() {
            return Err(TextError::Superseded);
        }
        let mut output = TextTile {
            key: request.key,
            size_px: request.size_px,
            rgba: vec![0; usize::from(request.size_px[0]) * usize::from(request.size_px[1]) * 4],
            missing_glyphs: 0,
            layout_lines: 0,
        };
        if request.text.is_empty()
            || request.note_size.iter().any(|v| *v <= TEXT_PADDING * 2.0)
            || (0..2).any(|axis| {
                request.origin_px[axis]
                    >= f64::from(request.note_size[axis] - TEXT_PADDING) * f64::from(request.scale)
                    || request.origin_px[axis] + f64::from(request.size_px[axis])
                        <= f64::from(TEXT_PADDING) * f64::from(request.scale)
            })
        {
            return Ok(output);
        }
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(FONT_SIZE, LINE_HEIGHT));
        buffer.set_size(Some(TEXT_PADDING.mul_add(-2.0, request.note_size[0])), None);
        buffer.set_wrap(Wrap::WordOrGlyph);
        buffer.set_text(&request.text, &Attrs::new(), Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let mut raster = SwashCache::new();
        let mut cached_bytes = 0;
        for run in buffer.layout_runs() {
            if cancelled() {
                return Err(TextError::Superseded);
            }
            output.layout_lines += 1;
            for glyph in run.glyphs {
                if cancelled() {
                    return Err(TextError::Superseded);
                }
                output.missing_glyphs += usize::from(glyph.glyph_id == 0);
                let physical = glyph.physical(
                    (
                        TEXT_PADDING * request.scale,
                        (run.line_y + TEXT_PADDING) * request.scale,
                    ),
                    request.scale,
                );
                let cached = raster.image_cache.contains_key(&physical.cache_key);
                let image = raster.get_image(&mut self.fonts, physical.cache_key);
                // Space and other non-painting glyphs legitimately have no bitmap.
                if let Some(image) = image {
                    if !cached {
                        cached_bytes += image.data.len();
                    }
                    paint(&mut output, request, image, [physical.x, physical.y])?;
                }
                // Bound retained glyph pixels; one newly rasterized glyph may temporarily exceed
                // the cache budget. Swash's scaler scratch and system-font memory are separate.
                if cached_bytes > 1_048_576 {
                    raster.image_cache.clear();
                    cached_bytes = 0;
                }
            }
        }
        Ok(output)
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "glyph dimensions are u32; clipped pixel coordinates are nonnegative and below the 512-pixel tile bound"
)]
fn paint(
    output: &mut TextTile,
    request: &TextTileRequest,
    image: &SwashImage,
    position: [i32; 2],
) -> Result<(), TextError> {
    let channels = match image.content {
        SwashContent::Mask => 1,
        SwashContent::Color => 4,
        SwashContent::SubpixelMask => return Err(TextError::RasterUnavailable),
    };
    let width = usize::try_from(image.placement.width).map_err(|_| TextError::RasterUnavailable)?;
    let height = usize::try_from(image.placement.height).map_err(|_| TextError::RasterUnavailable)?;
    if width.checked_mul(height).and_then(|v| v.checked_mul(channels)) != Some(image.data.len()) {
        return Err(TextError::RasterUnavailable);
    }
    let left = f64::from(position[0]) + f64::from(image.placement.left);
    let top = f64::from(position[1]) - f64::from(image.placement.top);
    let scale = f64::from(request.scale);
    let region = |axis: usize, start: f64, extent: usize| {
        let low = request.origin_px[axis].max(f64::from(TEXT_PADDING) * scale);
        let high = (request.origin_px[axis] + f64::from(request.size_px[axis]))
            .min(f64::from(request.note_size[axis] - TEXT_PADDING) * scale);
        ((low - start).ceil().clamp(0.0, extent as f64) as usize)
            ..((high - start).ceil().clamp(0.0, extent as f64) as usize)
    };
    let columns = region(0, left, width);
    for y in region(1, top, height) {
        for x in columns.clone() {
            let point = [left + x as f64, top + y as f64];
            let local = [point[0] - request.origin_px[0], point[1] - request.origin_px[1]];
            let offset = (y * width + x) * channels;
            let source = if channels == 1 {
                [
                    request.foreground[0],
                    request.foreground[1],
                    request.foreground[2],
                    image.data[offset],
                ]
            } else {
                image.data[offset..offset + 4]
                    .try_into()
                    .map_err(|_| TextError::RasterUnavailable)?
            };
            let destination = ((local[1] as usize) * usize::from(output.size_px[0]) + local[0] as usize) * 4;
            over(&mut output.rgba[destination..destination + 4], source);
        }
    }
    Ok(())
}

fn over(destination: &mut [u8], source: [u8; 4]) {
    let sa = u32::from(source[3]);
    let da = u32::from(destination[3]);
    let alpha = sa * 255 + da * (255 - sa);
    if alpha == 0 {
        return;
    }
    for channel in 0..3 {
        let color = u32::from(source[channel]) * sa * 255 + u32::from(destination[channel]) * da * (255 - sa);
        destination[channel] = u8::try_from((color + alpha / 2) / alpha).unwrap_or(255);
    }
    destination[3] = u8::try_from((alpha + 127) / 255).unwrap_or(255);
}
