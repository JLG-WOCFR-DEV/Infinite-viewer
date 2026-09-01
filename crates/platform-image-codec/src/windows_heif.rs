//! Windows Imaging Component boundary for HEIF/HEIC.

#![allow(
    unsafe_code,
    reason = "WIC is a COM API: this module is the sole raw Windows codec boundary, owns every COM interface until decoding finishes, keeps source bytes borrowed for the IWICStream lifetime, bounds every allocation, and clears metadata PROPVARIANT values"
)]

use std::ptr;

use thiserror::Error;
use windows::Win32::Foundation::{
    RPC_E_CHANGED_MODE, WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_UNKNOWNIMAGEFORMAT,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantClear, PropVariantToUInt16};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{HRESULT, w};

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
    #[error("Windows HEIF codec is unavailable; install HEIF Image Extensions and the required HEVC codec")]
    CodecUnavailable,
    #[error("Windows HEIF decoder rejected the image (HRESULT {hresult:#010x})")]
    InvalidImage { hresult: u32 },
    #[error("Windows image codec failed (HRESULT {hresult:#010x})")]
    Platform { hresult: u32 },
    #[error("HEIF image dimensions are zero or invalid")]
    InvalidDimensions,
    #[error("HEIF image exceeds the configured pixel limit")]
    PixelLimitExceeded,
    #[error("HEIF RGBA buffer size exceeds the platform address space")]
    BufferOverflow,
}

struct ComApartment {
    uninitialize: bool,
}

impl ComApartment {
    fn initialize() -> Result<Self, HeifDecodeError> {
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self { uninitialize: false });
        }
        if result.is_err() {
            return Err(platform_error(result));
        }
        Ok(Self { uninitialize: true })
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.uninitialize {
            unsafe { CoUninitialize() };
        }
    }
}

struct WicContext {
    factory: IWICImagingFactory,
    _apartment: ComApartment,
}

impl WicContext {
    fn initialize() -> Result<Self, HeifDecodeError> {
        let apartment = ComApartment::initialize()?;
        let factory = unsafe {
            CoCreateInstance::<_, IWICImagingFactory>(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
        }
        .map_err(|error| platform_error(error.code()))?;
        Ok(Self {
            factory,
            _apartment: apartment,
        })
    }

    fn with_frame<T>(
        &self,
        bytes: &[u8],
        operation: impl FnOnce(&IWICBitmapFrameDecode) -> Result<T, HeifDecodeError>,
    ) -> Result<T, HeifDecodeError> {
        let stream = unsafe { self.factory.CreateStream() }.map_err(|error| platform_error(error.code()))?;
        unsafe { stream.InitializeFromMemory(bytes) }.map_err(|error| platform_error(error.code()))?;
        let decoder = unsafe {
            self.factory
                .CreateDecoderFromStream(&stream, ptr::null(), WICDecodeMetadataCacheOnDemand)
        }
        .map_err(|error| decoder_error(error.code()))?;
        let frame = unsafe { decoder.GetFrame(0) }.map_err(|error| decoder_error(error.code()))?;
        operation(&frame)
    }
}

thread_local! {
    static WIC_CONTEXT: Result<WicContext, HeifDecodeError> = WicContext::initialize();
}

/// Reads HEIF metadata with the WIC codec installed on the current Windows system.
///
/// # Errors
///
/// Returns a capability error when the Store codec is missing, or a bounded decode error for
/// malformed input and invalid dimensions.
pub fn inspect_heif(bytes: &[u8], max_pixels: u64) -> Result<HeifMetadata, HeifDecodeError> {
    with_wic_context(|context| {
        context.with_frame(bytes, |frame| {
            let metadata = frame_metadata(frame)?;
            validate_pixel_count(metadata, max_pixels)?;
            Ok(metadata)
        })
    })
}

/// Decodes the first HEIF frame into straight 8-bit RGBA through Windows WIC.
///
/// # Errors
///
/// Returns a capability error when the Store codec is missing, or a bounded decode error for
/// malformed input, invalid dimensions and buffers that exceed the configured limits.
pub fn decode_heif(bytes: &[u8], max_pixels: u64) -> Result<DecodedHeif, HeifDecodeError> {
    with_wic_context(|context| {
        context.with_frame(bytes, |frame| {
            let metadata = frame_metadata(frame)?;
            let pixel_count = validate_pixel_count(metadata, max_pixels)?;
            let stride = metadata
                .width
                .checked_mul(4)
                .ok_or(HeifDecodeError::BufferOverflow)?;
            let byte_count = pixel_count
                .checked_mul(4)
                .and_then(|count| usize::try_from(count).ok())
                .ok_or(HeifDecodeError::BufferOverflow)?;
            let converter = unsafe { context.factory.CreateFormatConverter() }
                .map_err(|error| platform_error(error.code()))?;
            unsafe {
                converter.Initialize(
                    frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
            }
            .map_err(|error| decoder_error(error.code()))?;
            let mut rgba = vec![0_u8; byte_count];
            unsafe { converter.CopyPixels(ptr::null(), stride, &mut rgba) }
                .map_err(|error| decoder_error(error.code()))?;
            Ok(DecodedHeif { metadata, rgba })
        })
    })
}

fn with_wic_context<T>(
    operation: impl FnOnce(&WicContext) -> Result<T, HeifDecodeError>,
) -> Result<T, HeifDecodeError> {
    WIC_CONTEXT.with(|context| match context {
        Ok(context) => operation(context),
        Err(error) => Err(*error),
    })
}

fn frame_metadata(frame: &IWICBitmapFrameDecode) -> Result<HeifMetadata, HeifDecodeError> {
    let mut width = 0_u32;
    let mut height = 0_u32;
    unsafe { frame.GetSize(&raw mut width, &raw mut height) }.map_err(|error| decoder_error(error.code()))?;
    if width == 0 || height == 0 {
        return Err(HeifDecodeError::InvalidDimensions);
    }
    Ok(HeifMetadata {
        width,
        height,
        orientation_exif: frame_orientation(frame),
    })
}

fn frame_orientation(frame: &IWICBitmapFrameDecode) -> u8 {
    let Ok(reader) = (unsafe { frame.GetMetadataQueryReader() }) else {
        return 1;
    };
    for query in [w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}")] {
        let mut value = PROPVARIANT::default();
        let query_result = unsafe { reader.GetMetadataByName(query, &raw mut value) };
        let orientation = if query_result.is_ok() {
            unsafe { PropVariantToUInt16(&raw const value) }
                .ok()
                .and_then(|orientation| u8::try_from(orientation).ok())
                .filter(|orientation| (1..=8).contains(orientation))
        } else {
            None
        };
        let _ = unsafe { PropVariantClear(&raw mut value) };
        if let Some(orientation) = orientation {
            return orientation;
        }
    }
    1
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

const fn decoder_error(result: HRESULT) -> HeifDecodeError {
    if result.0 == WINCODEC_ERR_COMPONENTNOTFOUND.0 {
        HeifDecodeError::CodecUnavailable
    } else if result.0 == WINCODEC_ERR_UNKNOWNIMAGEFORMAT.0 {
        HeifDecodeError::InvalidImage {
            hresult: result.0.cast_unsigned(),
        }
    } else {
        HeifDecodeError::Platform {
            hresult: result.0.cast_unsigned(),
        }
    }
}

const fn platform_error(result: HRESULT) -> HeifDecodeError {
    HeifDecodeError::Platform {
        hresult: result.0.cast_unsigned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{HeifDecodeError, HeifMetadata, decoder_error, validate_pixel_count};
    use windows::Win32::Foundation::{WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_UNKNOWNIMAGEFORMAT};

    #[test]
    fn distinguishes_missing_wic_codec_from_invalid_heif() {
        assert_eq!(
            decoder_error(WINCODEC_ERR_COMPONENTNOTFOUND),
            HeifDecodeError::CodecUnavailable
        );
        assert!(matches!(
            decoder_error(WINCODEC_ERR_UNKNOWNIMAGEFORMAT),
            HeifDecodeError::InvalidImage { .. }
        ));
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
}
