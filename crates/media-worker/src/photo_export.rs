#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "bounded pixel coordinates and clamped color channels intentionally convert to raster integers"
)]

use crate::codec::{CodecError, DecodedPreview, decode_image_with_cancel, decode_selected_frame};
use atlas_media_protocol::{MediaSource, PhotoEditRecipe};
use std::sync::atomic::{AtomicBool, Ordering};
use viewport_engine::{
    adjust_photo_linear, linear_channel_to_srgb, photo_source_uv, srgb_channel_to_linear, valid_photo_color,
};

pub fn decode_edited_image(
    source: &MediaSource,
    recipe: &PhotoEditRecipe,
    cancel: &AtomicBool,
) -> Result<DecodedPreview, CodecError> {
    validate_recipe(recipe)?;
    let image = match recipe.frame {
        Some(frame) => decode_selected_frame(source, frame, cancel)?,
        None => decode_image_with_cancel(source, cancel)?,
    };
    transform_image(image, recipe, cancel)
}

fn validate_recipe(recipe: &PhotoEditRecipe) -> Result<(), CodecError> {
    let crop = recipe.crop_bits.map(f32::from_bits);
    let angle = f32::from_bits(recipe.straighten_bits);
    if recipe.quarter_turns > 3
        || !valid_photo_color(recipe.color)
        || !angle.is_finite()
        || angle.abs() > 45.0
        || crop.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        || crop[2] <= 0.0
        || crop[3] <= 0.0
        || crop[0] + crop[2] > 1.000_001
        || crop[1] + crop[3] > 1.000_001
    {
        return Err(CodecError::InvalidDecodedBuffer);
    }
    Ok(())
}

fn transform_image(
    mut image: DecodedPreview,
    recipe: &PhotoEditRecipe,
    cancel: &AtomicBool,
) -> Result<DecodedPreview, CodecError> {
    let source_width = image.descriptor.width;
    let source_height = image.descriptor.height;
    let (oriented_width, oriented_height) = if recipe.quarter_turns % 2 == 1 {
        (source_height, source_width)
    } else {
        (source_width, source_height)
    };
    let crop = recipe.crop_bits.map(f32::from_bits);
    let width = (f64::from(oriented_width) * f64::from(crop[2])).round().max(1.0) as u32;
    let height = (f64::from(oriented_height) * f64::from(crop[3])).round().max(1.0) as u32;
    let aspect = f64::from(oriented_width) / f64::from(oriented_height);
    let angle = f32::from_bits(recipe.straighten_bits);
    let mut rgba = vec![0; width as usize * height as usize * 4];
    for y in 0..height {
        if cancel.load(Ordering::Acquire) {
            return Err(CodecError::Cancelled);
        }
        for x in 0..width {
            let local = [
                (f64::from(x) + 0.5) / f64::from(width),
                (f64::from(y) + 0.5) / f64::from(height),
            ];
            let Some(uv) = photo_source_uv(local, crop, false, recipe.quarter_turns, angle, aspect) else {
                continue;
            };
            let pixel = sample_linear(&image.rgba, source_width, source_height, uv);
            let rgb = adjust_photo_linear([pixel[0], pixel[1], pixel[2]], recipe.color);
            let index = (y as usize * width as usize + x as usize) * 4;
            for channel in 0..3 {
                rgba[index + channel] = (linear_channel_to_srgb(rgb[channel]) * 255.0).round() as u8;
            }
            rgba[index + 3] = (pixel[3] * 255.0).round() as u8;
        }
    }
    image.descriptor.width = width;
    image.descriptor.height = height;
    image.descriptor.stride_bytes = width * 4;
    image.descriptor.content_hash = format!("blake3:{}", blake3::hash(&rgba).to_hex());
    image.rgba = rgba;
    Ok(image)
}

// Hardware texture filtering operates in linear light on straight RGBA, matching the preview.
fn sample_linear(rgba: &[u8], width: u32, height: u32, uv: [f32; 2]) -> [f32; 4] {
    let x = uv[0].mul_add(width as f32, -0.5);
    let y = uv[1].mul_add(height as f32, -0.5);
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let mut sample = [0.0; 4];
    for (px, py, weight) in [
        (x0, y0, (1.0 - fx) * (1.0 - fy)),
        (x0 + 1.0, y0, fx * (1.0 - fy)),
        (x0, y0 + 1.0, (1.0 - fx) * fy),
        (x0 + 1.0, y0 + 1.0, fx * fy),
    ] {
        let index = (py.clamp(0.0, (height - 1) as f32) as usize * width as usize
            + px.clamp(0.0, (width - 1) as f32) as usize)
            * 4;
        for channel in 0..3 {
            sample[channel] = srgb_channel_to_linear(f32::from(rgba[index + channel]) / 255.0)
                .mul_add(weight, sample[channel]);
        }
        sample[3] = (f32::from(rgba[index + 3]) / 255.0).mul_add(weight, sample[3]);
    }
    sample
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_media_protocol::{ColorSpace, ImageBufferDescriptor, ImageMetadata, PixelFormat};
    fn fixture() -> DecodedPreview {
        DecodedPreview {
            metadata: ImageMetadata {
                media_type: "image/png".into(),
                source_width: 2,
                source_height: 2,
                display_width: 2,
                display_height: 2,
                orientation: 1,
                byte_size: 0,
                modified_at_ms: None,
            },
            descriptor: ImageBufferDescriptor {
                width: 2,
                height: 2,
                stride_bytes: 8,
                pixel_format: PixelFormat::Rgba8Unorm,
                color_space: ColorSpace::Srgb,
                content_hash: String::new(),
            },
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64, 128, 128, 128, 0],
        }
    }
    fn recipe() -> PhotoEditRecipe {
        PhotoEditRecipe {
            quarter_turns: 0,
            straighten_bits: 0.0_f32.to_bits(),
            crop_bits: [0.0_f32, 0.0, 1.0, 1.0].map(f32::to_bits),
            color: [0, 1000, 1000],
            frame: None,
        }
    }
    #[test]
    fn neutral_export_and_quarter_turns_keep_pixels_and_alpha() -> Result<(), CodecError> {
        let cancel = AtomicBool::new(false);
        let result = transform_image(fixture(), &recipe(), &cancel)?;
        assert_eq!(result.rgba, fixture().rgba);
        let mut rotation = recipe();
        rotation.quarter_turns = 1;
        let result = transform_image(fixture(), &rotation, &cancel)?;
        assert_eq!(
            result.rgba,
            vec![0, 0, 255, 64, 255, 0, 0, 255, 128, 128, 128, 0, 0, 255, 0, 128]
        );
        Ok(())
    }
    #[test]
    fn crop_color_and_cancellation_use_the_preview_recipe() -> Result<(), CodecError> {
        let mut crop = recipe();
        crop.crop_bits = [0.5_f32, 0.0, 0.5, 1.0].map(f32::to_bits);
        let result = transform_image(fixture(), &crop, &AtomicBool::new(false))?;
        assert_eq!((result.descriptor.width, result.descriptor.height), (1, 2));
        assert_eq!(result.rgba, vec![0, 255, 0, 128, 128, 128, 128, 0]);
        crop.color = [1000, 1000, 0];
        let result = transform_image(fixture(), &crop, &AtomicBool::new(false))?;
        assert_eq!(result.rgba[0], result.rgba[1]);
        assert_eq!(result.rgba[1], result.rgba[2]);
        assert_eq!(result.rgba[3], 128);
        assert!(matches!(
            transform_image(fixture(), &crop, &AtomicBool::new(true)),
            Err(CodecError::Cancelled)
        ));
        crop.crop_bits[0] = f32::NAN.to_bits();
        assert!(validate_recipe(&crop).is_err());
        Ok(())
    }
}
