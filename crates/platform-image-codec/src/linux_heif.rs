//! libheif boundary for HEIF/HEIC on Linux.
//!
//! This is the analogue of macOS `ImageIO` and Windows WIC: a system HEVC decoder loaded
//! dynamically (`libheif.so`), not a GDK-Pixbuf plugin in the UI process.

#![allow(
    unsafe_code,
    reason = "libheif is a C API: this module is the sole Linux codec boundary, owns every context and image handle until decoding finishes, keeps source bytes borrowed for read-without-copy, and copies RGBA into a bounded Rust buffer"
)]

use std::ptr;
use std::sync::OnceLock;

use thiserror::Error;

const HEIF_OK: i32 = 0;
const HEIF_ERROR_INVALID_INPUT: i32 = 2;
const HEIF_ERROR_UNSUPPORTED_FILETYPE: i32 = 3;
const HEIF_ERROR_PLUGIN_LOADING: i32 = 11;
const HEIF_SUBERROR_UNSUPPORTED_CODEC: i32 = 3000;
const HEIF_SUBERROR_NO_MATCHING_DECODER: i32 = 6003;
const HEIF_COMPRESSION_HEVC: i32 = 1;
const HEIF_COLORSPACE_RGB: i32 = 1;
const HEIF_CHROMA_INTERLEAVED_RGBA: i32 = 11;
const HEIF_CHANNEL_INTERLEAVED: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeifMetadata {
    pub width: u32,
    pub height: u32,
    pub orientation_exif: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DecodedHeif {
    pub metadata: HeifMetadata,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum HeifDecodeError {
    #[error("Linux HEIF codec is unavailable; install libheif with an HEVC decoder such as libde265")]
    CodecUnavailable,
    #[error("Linux HEIF decoder rejected the image (code {code})")]
    InvalidImage { code: i32 },
    #[error("Linux HEIF decoder failed (code {code})")]
    Platform { code: i32 },
    #[error("HEIF image dimensions are zero or invalid")]
    InvalidDimensions,
    #[error("HEIF image exceeds the configured pixel limit")]
    PixelLimitExceeded,
    #[error("HEIF RGBA buffer size exceeds the platform address space")]
    BufferOverflow,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct HeifError {
    code: i32,
    subcode: i32,
    message: *const core::ffi::c_char,
}

enum HeifContext {}
enum HeifImageHandle {}
enum HeifImage {}

unsafe extern "C" {
    fn heif_init(params: *mut core::ffi::c_void) -> HeifError;
    fn heif_have_decoder_for_format(format: i32) -> i32;
    fn heif_context_alloc() -> *mut HeifContext;
    fn heif_context_free(ctx: *mut HeifContext);
    fn heif_context_set_max_decoding_threads(ctx: *mut HeifContext, max_threads: i32);
    fn heif_context_read_from_memory_without_copy(
        ctx: *mut HeifContext,
        mem: *const core::ffi::c_void,
        size: usize,
        options: *const core::ffi::c_void,
    ) -> HeifError;
    fn heif_context_get_primary_image_handle(
        ctx: *mut HeifContext,
        out_handle: *mut *mut HeifImageHandle,
    ) -> HeifError;
    fn heif_image_handle_release(handle: *const HeifImageHandle);
    fn heif_image_handle_get_width(handle: *const HeifImageHandle) -> i32;
    fn heif_image_handle_get_height(handle: *const HeifImageHandle) -> i32;
    fn heif_decode_image(
        handle: *const HeifImageHandle,
        out_img: *mut *mut HeifImage,
        colorspace: i32,
        chroma: i32,
        options: *const core::ffi::c_void,
    ) -> HeifError;
    fn heif_image_get_plane_readonly2(
        image: *const HeifImage,
        channel: i32,
        out_stride: *mut usize,
    ) -> *const u8;
    fn heif_image_release(image: *const HeifImage);
}

struct LibraryReady;

static LIBRARY: OnceLock<Result<LibraryReady, HeifDecodeError>> = OnceLock::new();

struct OwnedContext {
    raw: *mut HeifContext,
}

impl Drop for OwnedContext {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { heif_context_free(self.raw) };
        }
    }
}

struct OwnedHandle {
    raw: *mut HeifImageHandle,
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { heif_image_handle_release(self.raw) };
        }
    }
}

struct OwnedImage {
    raw: *mut HeifImage,
}

impl Drop for OwnedImage {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { heif_image_release(self.raw) };
        }
    }
}

/// Reads HEIF metadata with the system libheif HEVC decoder.
///
/// # Errors
///
/// Returns a capability error when libheif or its HEVC plugin is missing, or a bounded decode
/// error for malformed input and invalid dimensions.
pub fn inspect_heif(bytes: &[u8], max_pixels: u64) -> Result<HeifMetadata, HeifDecodeError> {
    with_primary_handle(bytes, |handle| {
        let metadata = handle_metadata(handle)?;
        validate_pixel_count(metadata, max_pixels)?;
        Ok(metadata)
    })
}

/// Decodes the primary HEIF image into straight 8-bit RGBA through libheif.
///
/// Geometric HEIF transforms are applied by libheif, so the returned orientation is identity.
///
/// # Errors
///
/// Returns a capability error when libheif or its HEVC plugin is missing, or a bounded decode
/// error for malformed input, invalid dimensions and buffers that exceed the configured limits.
pub fn decode_heif(bytes: &[u8], max_pixels: u64) -> Result<DecodedHeif, HeifDecodeError> {
    with_primary_handle(bytes, |handle| {
        let metadata = handle_metadata(handle)?;
        let pixel_count = validate_pixel_count(metadata, max_pixels)?;
        let row_bytes = metadata
            .width
            .checked_mul(4)
            .ok_or(HeifDecodeError::BufferOverflow)?;
        let byte_count = pixel_count
            .checked_mul(4)
            .and_then(|count| usize::try_from(count).ok())
            .ok_or(HeifDecodeError::BufferOverflow)?;
        let mut image_ptr = ptr::null_mut();
        map_error(unsafe {
            heif_decode_image(
                handle,
                &raw mut image_ptr,
                HEIF_COLORSPACE_RGB,
                HEIF_CHROMA_INTERLEAVED_RGBA,
                ptr::null(),
            )
        })?;
        if image_ptr.is_null() {
            return Err(HeifDecodeError::Platform { code: HEIF_OK });
        }
        let image = OwnedImage { raw: image_ptr };
        let mut stride = 0_usize;
        let plane =
            unsafe { heif_image_get_plane_readonly2(image.raw, HEIF_CHANNEL_INTERLEAVED, &raw mut stride) };
        let row_len = usize::try_from(row_bytes).map_err(|_| HeifDecodeError::BufferOverflow)?;
        if plane.is_null() || stride < row_len {
            return Err(HeifDecodeError::BufferOverflow);
        }
        let mut rgba = vec![0_u8; byte_count];
        for row in 0..metadata.height {
            let row_index = usize::try_from(row).map_err(|_| HeifDecodeError::BufferOverflow)?;
            let src_offset = row_index
                .checked_mul(stride)
                .ok_or(HeifDecodeError::BufferOverflow)?;
            let dst_offset = row_index
                .checked_mul(row_len)
                .ok_or(HeifDecodeError::BufferOverflow)?;
            let src = unsafe { std::slice::from_raw_parts(plane.add(src_offset), row_len) };
            let dst = rgba
                .get_mut(
                    dst_offset
                        ..dst_offset
                            .checked_add(row_len)
                            .ok_or(HeifDecodeError::BufferOverflow)?,
                )
                .ok_or(HeifDecodeError::BufferOverflow)?;
            dst.copy_from_slice(src);
        }
        Ok(DecodedHeif { metadata, rgba })
    })
}

fn with_primary_handle<T>(
    bytes: &[u8],
    operation: impl FnOnce(*const HeifImageHandle) -> Result<T, HeifDecodeError>,
) -> Result<T, HeifDecodeError> {
    ensure_library()?;
    let raw = unsafe { heif_context_alloc() };
    if raw.is_null() {
        return Err(HeifDecodeError::CodecUnavailable);
    }
    let context = OwnedContext { raw };
    unsafe { heif_context_set_max_decoding_threads(context.raw, 0) };
    map_error(unsafe {
        heif_context_read_from_memory_without_copy(
            context.raw,
            bytes.as_ptr().cast(),
            bytes.len(),
            ptr::null(),
        )
    })?;
    let mut handle_ptr = ptr::null_mut();
    map_error(unsafe { heif_context_get_primary_image_handle(context.raw, &raw mut handle_ptr) })?;
    if handle_ptr.is_null() {
        return Err(HeifDecodeError::InvalidDimensions);
    }
    let handle = OwnedHandle { raw: handle_ptr };
    operation(handle.raw)
}

fn ensure_library() -> Result<(), HeifDecodeError> {
    match LIBRARY.get_or_init(|| {
        let error = unsafe { heif_init(ptr::null_mut()) };
        if error.code != HEIF_OK {
            return Err(HeifDecodeError::CodecUnavailable);
        }
        if unsafe { heif_have_decoder_for_format(HEIF_COMPRESSION_HEVC) } == 0 {
            return Err(HeifDecodeError::CodecUnavailable);
        }
        Ok(LibraryReady)
    }) {
        Ok(LibraryReady) => Ok(()),
        Err(error) => Err(*error),
    }
}

fn handle_metadata(handle: *const HeifImageHandle) -> Result<HeifMetadata, HeifDecodeError> {
    let width = unsafe { heif_image_handle_get_width(handle) };
    let height = unsafe { heif_image_handle_get_height(handle) };
    if width <= 0 || height <= 0 {
        return Err(HeifDecodeError::InvalidDimensions);
    }
    Ok(HeifMetadata {
        width: u32::try_from(width).map_err(|_| HeifDecodeError::InvalidDimensions)?,
        height: u32::try_from(height).map_err(|_| HeifDecodeError::InvalidDimensions)?,
        orientation_exif: 1,
    })
}

fn validate_pixel_count(metadata: HeifMetadata, max_pixels: u64) -> Result<u64, HeifDecodeError> {
    let pixels = u64::from(metadata.width)
        .checked_mul(u64::from(metadata.height))
        .ok_or(HeifDecodeError::BufferOverflow)?;
    if pixels > max_pixels {
        return Err(HeifDecodeError::PixelLimitExceeded);
    }
    Ok(pixels)
}

const fn map_error(error: HeifError) -> Result<(), HeifDecodeError> {
    if error.code == HEIF_OK {
        return Ok(());
    }
    if error.code == HEIF_ERROR_PLUGIN_LOADING
        || error.subcode == HEIF_SUBERROR_NO_MATCHING_DECODER
        || error.subcode == HEIF_SUBERROR_UNSUPPORTED_CODEC
    {
        return Err(HeifDecodeError::CodecUnavailable);
    }
    if error.code == HEIF_ERROR_INVALID_INPUT || error.code == HEIF_ERROR_UNSUPPORTED_FILETYPE {
        return Err(HeifDecodeError::InvalidImage { code: error.code });
    }
    Err(HeifDecodeError::Platform { code: error.code })
}

#[cfg(test)]
mod tests {
    use super::{HeifDecodeError, HeifError, HeifMetadata, inspect_heif, map_error, validate_pixel_count};
    use std::ptr;

    #[test]
    fn distinguishes_missing_hevc_decoder_from_invalid_heif() {
        assert_eq!(
            map_error(HeifError {
                code: 11,
                subcode: 6003,
                message: ptr::null(),
            }),
            Err(HeifDecodeError::CodecUnavailable)
        );
        assert_eq!(
            map_error(HeifError {
                code: 2,
                subcode: 100,
                message: ptr::null(),
            }),
            Err(HeifDecodeError::InvalidImage { code: 2 })
        );
    }

    #[test]
    fn rejects_dimensions_above_the_caller_limit() {
        let metadata = HeifMetadata {
            width: 20_000,
            height: 20_000,
            orientation_exif: 1,
        };
        assert_eq!(
            validate_pixel_count(metadata, 250_000_000),
            Err(HeifDecodeError::PixelLimitExceeded)
        );
    }

    #[test]
    fn malformed_heic_is_invalid_not_a_missing_codec() {
        let bytes = b"\0\0\0\x18ftypheic\0\0\0\0heic";
        assert!(
            matches!(
                inspect_heif(bytes, 250_000_000),
                Err(HeifDecodeError::InvalidImage { .. })
            ),
            "truncated HEIC must fail closed without aborting"
        );
    }

    #[test]
    fn inspects_and_decodes_the_imageio_heic_fixture() {
        use super::decode_heif;
        use base64::Engine as _;

        let encoded = include_str!("../../../tests/fixtures/macos-imageio-tiny.heic.b64");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .unwrap_or_else(|error| unreachable!("HEIC fixture must decode: {error}"));
        let metadata = inspect_heif(&bytes, 250_000_000)
            .unwrap_or_else(|error| unreachable!("libheif must inspect the ImageIO fixture: {error}"));
        assert_eq!((metadata.width, metadata.height), (512, 384));
        assert_eq!(metadata.orientation_exif, 1);
        let decoded = decode_heif(&bytes, 250_000_000)
            .unwrap_or_else(|error| unreachable!("libheif must decode the ImageIO fixture: {error}"));
        assert_eq!(decoded.rgba.len(), 512 * 384 * 4);
        assert_eq!(decode_heif(&bytes, 1), Err(HeifDecodeError::PixelLimitExceeded));
    }
}
