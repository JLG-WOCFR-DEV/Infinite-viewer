#![forbid(unsafe_code)]

use avif_rust::{AvifInfo, CleanAperture, DecoderError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AvifCodecError {
    #[error("AVIF container or decode error: {0}")]
    Decoder(#[from] DecoderError),
    #[error("AVIF decoder aborted while processing malformed input")]
    BackendPanicked,
    #[error("AVIF dimensions are missing or invalid")]
    InvalidDimensions,
    #[error("AVIF source exceeds the configured pixel limit")]
    PixelLimitExceeded,
    #[error("decoded AVIF dimensions differ from the validated container dimensions")]
    DimensionMismatch,
    #[error("decoded AVIF buffer is inconsistent with its dimensions")]
    InvalidDecodedBuffer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvifMetadata {
    pub width: u32,
    pub height: u32,
    pub has_alpha: bool,
}

#[derive(Debug)]
pub struct DecodedAvif {
    pub metadata: AvifMetadata,
    pub rgba: Vec<u8>,
}

/// Inspects bounded AVIF metadata and applies container-level display transforms.
///
/// # Errors
///
/// Returns an error when the container is malformed, the dimensions are inconsistent, the decoder panics, or the
/// configured pixel limit is exceeded.
pub fn inspect_avif(bytes: &[u8], max_source_pixels: u64) -> Result<AvifMetadata, AvifCodecError> {
    let info = catch_backend(|| avif_rust::container::parse_avif(bytes))?;
    metadata_from_info(&info, max_source_pixels)
}

/// Decodes one bounded AVIF still image into straight RGBA8 pixels.
///
/// # Errors
///
/// Returns an error when inspection or decoding fails, the decoded dimensions disagree with the validated metadata,
/// the output buffer is inconsistent, or the configured pixel limit is exceeded.
pub fn decode_avif(bytes: &[u8], max_source_pixels: u64) -> Result<DecodedAvif, AvifCodecError> {
    let metadata = inspect_avif(bytes, max_source_pixels)?;
    let decoded = catch_backend(|| avif_rust::image_from_bytes(bytes))?;
    let width = u32::try_from(decoded.width).map_err(|_| AvifCodecError::InvalidDimensions)?;
    let height = u32::try_from(decoded.height).map_err(|_| AvifCodecError::InvalidDimensions)?;
    if (width, height) != (metadata.width, metadata.height) {
        return Err(AvifCodecError::DimensionMismatch);
    }
    ensure_pixel_limit(width, height, max_source_pixels)?;
    let expected_len = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or(AvifCodecError::InvalidDecodedBuffer)?;
    if decoded.rgba.len() != expected_len {
        return Err(AvifCodecError::InvalidDecodedBuffer);
    }
    Ok(DecodedAvif {
        metadata,
        rgba: decoded.rgba,
    })
}

fn catch_backend<T>(operation: impl FnOnce() -> Result<T, DecoderError>) -> Result<T, AvifCodecError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
        .map_err(|_| AvifCodecError::BackendPanicked)?
        .map_err(AvifCodecError::from)
}

fn metadata_from_info(info: &AvifInfo, max_source_pixels: u64) -> Result<AvifMetadata, AvifCodecError> {
    let (source_width, source_height) = info.primary_grid.as_ref().map_or_else(
        || {
            info.width
                .zip(info.height)
                .ok_or(AvifCodecError::InvalidDimensions)
        },
        |grid| Ok((grid.output_width, grid.output_height)),
    )?;
    ensure_pixel_limit(source_width, source_height, max_source_pixels)?;

    let (mut width, mut height) = match info.clean_aperture {
        Some(aperture) => clean_aperture_dimensions(source_width, source_height, aperture)?,
        None => (source_width, source_height),
    };
    if info.rotation.is_some_and(|rotation| rotation.angle % 2 == 1) {
        std::mem::swap(&mut width, &mut height);
    }
    ensure_pixel_limit(width, height, max_source_pixels)?;
    Ok(AvifMetadata {
        width,
        height,
        has_alpha: !info.alpha_auxiliary_items.is_empty() || info.alpha_grid.is_some(),
    })
}

fn clean_aperture_dimensions(
    image_width: u32,
    image_height: u32,
    aperture: CleanAperture,
) -> Result<(u32, u32), AvifCodecError> {
    if aperture.width_d == 0
        || aperture.height_d == 0
        || aperture.horizontal_offset_d == 0
        || aperture.vertical_offset_d == 0
    {
        return Err(AvifCodecError::InvalidDimensions);
    }
    let width = aperture.width_n / aperture.width_d;
    let height = aperture.height_n / aperture.height_d;
    let signed_offsets = (
        i32::from_be_bytes(aperture.horizontal_offset_n.to_be_bytes()),
        i32::from_be_bytes(aperture.vertical_offset_n.to_be_bytes()),
    );
    let offsets = (
        i64::from(signed_offsets.0) / i64::from(aperture.horizontal_offset_d),
        i64::from(signed_offsets.1) / i64::from(aperture.vertical_offset_d),
    );
    let start_x = i64::from(image_width) / 2 + offsets.0 - i64::from(width) / 2;
    let start_y = i64::from(image_height) / 2 + offsets.1 - i64::from(height) / 2;
    let end_x = u64::try_from(start_x)
        .ok()
        .and_then(|start| start.checked_add(u64::from(width)));
    let end_y = u64::try_from(start_y)
        .ok()
        .and_then(|start| start.checked_add(u64::from(height)));
    if width == 0
        || height == 0
        || start_x < 0
        || start_y < 0
        || end_x > Some(u64::from(image_width))
        || end_y > Some(u64::from(image_height))
    {
        return Err(AvifCodecError::InvalidDimensions);
    }
    Ok((width, height))
}

fn ensure_pixel_limit(width: u32, height: u32, max_source_pixels: u64) -> Result<(), AvifCodecError> {
    if width == 0 || height == 0 {
        return Err(AvifCodecError::InvalidDimensions);
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(AvifCodecError::PixelLimitExceeded)?;
    if pixels > max_source_pixels {
        return Err(AvifCodecError::PixelLimitExceeded);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use avif_rust::CleanAperture;

    use super::{AvifCodecError, clean_aperture_dimensions, ensure_pixel_limit};

    #[test]
    fn clean_aperture_dimensions_match_the_decoder_contract() -> Result<(), AvifCodecError> {
        let aperture = CleanAperture {
            width_n: 120,
            width_d: 1,
            height_n: 80,
            height_d: 1,
            horizontal_offset_n: 0,
            horizontal_offset_d: 1,
            vertical_offset_n: 0,
            vertical_offset_d: 1,
        };
        assert_eq!(clean_aperture_dimensions(200, 100, aperture)?, (120, 80));
        Ok(())
    }

    #[test]
    fn invalid_aperture_and_excessive_pixels_fail_closed() {
        let invalid = CleanAperture {
            width_n: 1,
            width_d: 0,
            height_n: 1,
            height_d: 1,
            horizontal_offset_n: 0,
            horizontal_offset_d: 1,
            vertical_offset_n: 0,
            vertical_offset_d: 1,
        };
        assert!(matches!(
            clean_aperture_dimensions(1, 1, invalid),
            Err(AvifCodecError::InvalidDimensions)
        ));
        assert!(matches!(
            ensure_pixel_limit(20, 20, 399),
            Err(AvifCodecError::PixelLimitExceeded)
        ));
    }
}
