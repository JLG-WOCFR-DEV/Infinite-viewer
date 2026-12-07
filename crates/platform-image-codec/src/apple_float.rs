//! `ImageIO` decoding to half-float extended linear Rec.2020 (macOS), for the v2 working-space path.
//!
//! `ImageIO` decodes the primary image; `ColorSync` draws it into a 16-bit float bitmap in
//! `kCGColorSpaceExtendedLinearITUR_2020`, which keeps colours outside Rec.2020 and values above 1.0. The V1 path
//! (`imageio`'s 8-bit BGRA) is unchanged; this module adds the v2 path beside it.
//!
//! [`apple_gain_map`] returns the image's gain map as `ImageIO` holds it, and [`decode_apple_float_hdr`] its own
//! rendering with the map applied, the reference for the CPU application in `decoded-image`.
//!
//! [`decode_apple_float_samples`] returns the float samples `ImageIO` decoded instead, with no colour matching, for
//! a caller that manages colour itself: `ImageIO` labels an `OpenEXR` file with XYZ chromaticities as D50 CIE XYZ,
//! so `ColorSync` would adapt a white the file does not intend.

#![allow(
    unsafe_code,
    reason = "CoreFoundation, ImageIO and CoreGraphics are C APIs: this module is the sole raw boundary for them, \
              releases every object it creates or copies through `Owned`, keeps the source bytes borrowed while the \
              CFData wraps them, and hands CoreGraphics a buffer it owns and sized from the checked dimensions"
)]

use std::ffi::c_void;

use half::f16;
use thiserror::Error;

type CFTypeRef = *const c_void;
type CFIndex = isize;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

/// `kCFNumberSInt64Type`.
const CF_NUMBER_SINT64: CFIndex = 4;
/// `kCFNumberFloat64Type`.
const CF_NUMBER_FLOAT64: CFIndex = 6;
/// `kCFStringEncodingUTF8`.
const CF_STRING_UTF8: u32 = 0x0800_0100;
/// `kCGImageAlphaPremultipliedLast | kCGBitmapFloatComponents | kCGBitmapByteOrder16Little`.
const HALF_FLOAT_RGBA: u32 = 1 | (1 << 8) | (1 << 12);
const CHANNELS: usize = 4;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreateWithBytesNoCopy(
        allocator: CFTypeRef,
        bytes: *const u8,
        length: CFIndex,
        deallocator: CFTypeRef,
    ) -> CFTypeRef;
    fn CFDataGetLength(data: CFTypeRef) -> CFIndex;
    fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberCreate(allocator: CFTypeRef, number_type: CFIndex, value_ptr: *const c_void) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, number_type: CFIndex, value: *mut c_void) -> u8;
    fn CFStringCreateWithBytes(
        allocator: CFTypeRef,
        bytes: *const u8,
        length: CFIndex,
        encoding: u32,
        is_external: u8,
    ) -> CFTypeRef;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    fn CFRelease(object: CFTypeRef);
    static kCFAllocatorNull: CFTypeRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceGetCount(source: CFTypeRef) -> usize;
    fn CGImageSourceGetPrimaryImageIndex(source: CFTypeRef) -> usize;
    fn CGImageSourceCopyPropertiesAtIndex(source: CFTypeRef, index: usize, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceCreateImageAtIndex(source: CFTypeRef, index: usize, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceCreateThumbnailAtIndex(source: CFTypeRef, index: usize, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceCopyAuxiliaryDataInfoAtIndex(
        source: CFTypeRef,
        index: usize,
        auxiliary_type: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageMetadataCreateXMPData(metadata: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    static kCGImagePropertyPixelWidth: CFTypeRef;
    static kCGImagePropertyPixelHeight: CFTypeRef;
    static kCGImagePropertyOrientation: CFTypeRef;
    static kCGImagePropertyDepth: CFTypeRef;
    static kCGImagePropertyWidth: CFTypeRef;
    static kCGImagePropertyHeight: CFTypeRef;
    static kCGImagePropertyBytesPerRow: CFTypeRef;
    static kCGImagePropertyPixelFormat: CFTypeRef;
    static kCGImagePropertyMakerAppleDictionary: CFTypeRef;
    static kCGImageAuxiliaryDataTypeHDRGainMap: CFTypeRef;
    static kCGImageAuxiliaryDataTypeISOGainMap: CFTypeRef;
    static kCGImageAuxiliaryDataInfoData: CFTypeRef;
    static kCGImageAuxiliaryDataInfoDataDescription: CFTypeRef;
    static kCGImageAuxiliaryDataInfoMetadata: CFTypeRef;
    static kCGImageAuxiliaryDataInfoColorSpace: CFTypeRef;
    static kCGImageSourceDecodeRequest: CFTypeRef;
    static kCGImageSourceDecodeToHDR: CFTypeRef;
    static kCGImageSourceCreateThumbnailFromImageIfAbsent: CFTypeRef;
    static kCGImageSourceCreateThumbnailWithTransform: CFTypeRef;
    static kCGImageSourceThumbnailMaxPixelSize: CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageGetWidth(image: CFTypeRef) -> usize;
    fn CGImageGetHeight(image: CFTypeRef) -> usize;
    fn CGImageGetBitsPerComponent(image: CFTypeRef) -> usize;
    fn CGImageGetColorSpace(image: CFTypeRef) -> CFTypeRef;
    fn CGImageGetBitsPerPixel(image: CFTypeRef) -> usize;
    fn CGImageGetBytesPerRow(image: CFTypeRef) -> usize;
    fn CGImageGetBitmapInfo(image: CFTypeRef) -> u32;
    fn CGImageGetDataProvider(image: CFTypeRef) -> CFTypeRef;
    fn CGDataProviderCopyData(provider: CFTypeRef) -> CFTypeRef;
    fn CGColorSpaceGetNumberOfComponents(space: CFTypeRef) -> usize;
    fn CGColorSpaceCreateWithName(name: CFTypeRef) -> CFTypeRef;
    fn CGColorSpaceCopyICCData(space: CFTypeRef) -> CFTypeRef;
    fn CGColorSpaceUsesITUR_2100TF(space: CFTypeRef) -> bool;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CFTypeRef,
        bitmap_info: u32,
    ) -> CFTypeRef;
    fn CGContextDrawImage(context: CFTypeRef, rect: CGRect, image: CFTypeRef);
    static kCGColorSpaceExtendedLinearITUR_2020: CFTypeRef;
}

/// A Core Foundation object this module created or copied, released on drop.
struct Owned(CFTypeRef);

impl Owned {
    /// Takes ownership of `object`, or `None` when the API returned NULL.
    const fn new(object: CFTypeRef) -> Option<Self> {
        // Not `then_some`: it would build, then drop and release, an `Owned` around NULL.
        if object.is_null() {
            None
        } else {
            Some(Self(object))
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: `Owned` only holds non-null objects returned by a Create or Copy function, released once.
        unsafe { CFRelease(self.0) };
    }
}

/// Primary image of an `ImageIO` source, in extended linear Rec.2020 half-float.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedAppleFloat {
    pub width: u32,
    pub height: u32,
    /// Straight-alpha RGBA, f16 bit patterns, in `kCGColorSpaceExtendedLinearITUR_2020`: unclamped, with SDR white
    /// at 1.0. Rows are not yet oriented.
    pub rgba_f16: Vec<u16>,
    /// EXIF orientation of the primary image (1 when absent).
    pub orientation_exif: u8,
    /// Bits per component the source stores, when `ImageIO` reports it.
    pub source_bits: Option<u8>,
    /// The ICC data of the image's colour space, as `ImageIO` built it from the file.
    pub icc_profile: Option<Vec<u8>>,
    /// Whether the source uses a BT.2100 transfer (PQ or HLG): its extended values then carry HDR highlights.
    pub itur_2100_transfer: bool,
}

/// An `ImageIO` float decode that failed.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum AppleFloatError {
    #[error("ImageIO cannot read the source")]
    InvalidSource,
    #[error("ImageIO source has no image")]
    NoImage,
    #[error("ImageIO image exceeds the pixel limit")]
    PixelLimitExceeded,
    #[error("CoreGraphics could not create the float bitmap")]
    BitmapUnavailable,
    #[error("ImageIO image dimensions are invalid")]
    InvalidDimensions,
    #[error("ImageIO decoded the image to a sample layout other than 16- or 32-bit float")]
    UnsupportedLayout,
}

/// The primary image of an `ImageIO` source as `ImageIO` decoded it: float samples before any colour matching.
#[derive(Debug, Clone, PartialEq)]
pub struct AppleFloatSamples {
    pub width: u32,
    pub height: u32,
    /// Interleaved channels per pixel: the colour space's components (1 or 3), then alpha when present.
    pub channels: u8,
    /// Samples as stored, unclamped. Rows are not yet oriented.
    pub samples: Vec<f32>,
    /// Whether the alpha channel is premultiplied into the colour channels.
    pub premultiplied: bool,
    /// EXIF orientation of the primary image (1 when absent).
    pub orientation_exif: u8,
    /// Bits per component the source stores, when `ImageIO` reports it.
    pub source_bits: Option<u8>,
    /// The ICC data of the colour space `ImageIO` gave the samples.
    pub icc_profile: Option<Vec<u8>>,
}

/// `kCGBitmapFloatComponents`.
const FLOAT_COMPONENTS: u32 = 1 << 8;
/// `kCGBitmapAlphaInfoMask` and `kCGBitmapByteOrderMask`.
const ALPHA_INFO: u32 = 0x1f;
const BYTE_ORDER: u32 = 0x7000;

/// Decodes the primary image of `bytes` (HEIC, HEIF, or any format `ImageIO` reads) to half-float extended linear
/// Rec.2020.
///
/// # Errors
///
/// Returns an [`AppleFloatError`] when `ImageIO` cannot read the source, the image exceeds `max_pixels`, or the bitmap
/// cannot be created.
pub fn decode_apple_float(bytes: &[u8], max_pixels: u64) -> Result<DecodedAppleFloat, AppleFloatError> {
    decode_float(bytes, max_pixels, false)
}

/// [`decode_apple_float`] with the image's gain map applied by `ImageIO`, up to the map's full headroom. This is
/// the reference the CPU application of a gain map is compared with.
///
/// # Errors
///
/// As [`decode_apple_float`].
pub fn decode_apple_float_hdr(bytes: &[u8], max_pixels: u64) -> Result<DecodedAppleFloat, AppleFloatError> {
    decode_float(bytes, max_pixels, true)
}

/// Decodes a fast thumbnail (at most `max_edge` px on the longest side, already EXIF-oriented) through
/// `CGImageSourceCreateThumbnailAtIndex` into half-float extended linear Rec.2020.
///
/// Uses embedded EXIF thumbnails or hardware DCT subsampling when `ImageIO` supports it, avoiding a full-resolution
/// decode for gallery tiles.
///
/// # Errors
///
/// Returns an [`AppleFloatError`] when `ImageIO` cannot read the source or produce a thumbnail.
pub fn decode_apple_float_thumbnail(
    bytes: &[u8],
    max_edge: u32,
    max_pixels: u64,
) -> Result<DecodedAppleFloat, AppleFloatError> {
    let max_edge = max_edge.max(1);
    let length = CFIndex::try_from(bytes.len()).map_err(|_| AppleFloatError::InvalidSource)?;
    // SAFETY: the CFData borrows `bytes` (kCFAllocatorNull never frees them) and is released before returning.
    let data = Owned::new(unsafe {
        CFDataCreateWithBytesNoCopy(std::ptr::null(), bytes.as_ptr(), length, kCFAllocatorNull)
    })
    .ok_or(AppleFloatError::InvalidSource)?;
    // SAFETY: `data` is a valid CFData; a NULL options dictionary is allowed.
    let source = Owned::new(unsafe { CGImageSourceCreateWithData(data.0, std::ptr::null()) })
        .ok_or(AppleFloatError::InvalidSource)?;
    // SAFETY: `source` is a valid CGImageSource.
    if unsafe { CGImageSourceGetCount(source.0) } == 0 {
        return Err(AppleFloatError::NoImage);
    }
    // SAFETY: as above.
    let index = unsafe { CGImageSourceGetPrimaryImageIndex(source.0) };
    let (_, _, source_bits) = properties(&source, index);
    let max_size_i64 = i64::from(max_edge);
    // SAFETY: `max_size_i64` lives across `CFNumberCreate`; the resulting CFNumber is released by `Owned`.
    let max_size_num = Owned::new(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            CF_NUMBER_SINT64,
            (&raw const max_size_i64).cast(),
        )
    })
    .ok_or(AppleFloatError::BitmapUnavailable)?;
    // SAFETY: static CF keys/booleans and `max_size_num` are valid CF objects; `CFDictionaryCreate` retains them.
    let options = Owned::new(unsafe {
        let keys = [
            kCGImageSourceCreateThumbnailFromImageIfAbsent,
            kCGImageSourceCreateThumbnailWithTransform,
            kCGImageSourceThumbnailMaxPixelSize,
        ];
        let values = [kCFBooleanTrue, kCFBooleanTrue, max_size_num.0];
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            3,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        )
    })
    .ok_or(AppleFloatError::BitmapUnavailable)?;
    // SAFETY: `source` and `options` are valid CF objects; `index` is the primary image index.
    let image = Owned::new(unsafe { CGImageSourceCreateThumbnailAtIndex(source.0, index, options.0) })
        .ok_or(AppleFloatError::NoImage)?;
    // SAFETY: `image` is a valid CGImage; getters do not transfer ownership.
    let (width, height, bits, space) = unsafe {
        (
            CGImageGetWidth(image.0),
            CGImageGetHeight(image.0),
            CGImageGetBitsPerComponent(image.0),
            CGImageGetColorSpace(image.0),
        )
    };
    check_pixels(width, height, max_pixels)?;
    let (icc_profile, itur_2100_transfer) = colour_space(space);
    let rgba_f16 = draw(&image, width, height)?;
    Ok(DecodedAppleFloat {
        width: u32::try_from(width).map_err(|_| AppleFloatError::InvalidDimensions)?,
        height: u32::try_from(height).map_err(|_| AppleFloatError::InvalidDimensions)?,
        rgba_f16,
        // `kCGImageSourceCreateThumbnailWithTransform` already applied EXIF orientation.
        orientation_exif: 1,
        source_bits: source_bits.or_else(|| u8::try_from(bits).ok()),
        icc_profile,
        itur_2100_transfer,
    })
}

fn decode_float(
    bytes: &[u8],
    max_pixels: u64,
    apply_gain_map: bool,
) -> Result<DecodedAppleFloat, AppleFloatError> {
    let primary = Primary::open(bytes, max_pixels, apply_gain_map)?;
    let Primary {
        image,
        width,
        height,
        bits,
        space,
        orientation_exif,
        source_bits,
        _source,
    } = primary;
    let (icc_profile, itur_2100_transfer) = colour_space(space);
    let rgba_f16 = draw(&image, width, height)?;
    Ok(DecodedAppleFloat {
        width: u32::try_from(width).map_err(|_| AppleFloatError::InvalidDimensions)?,
        height: u32::try_from(height).map_err(|_| AppleFloatError::InvalidDimensions)?,
        rgba_f16,
        orientation_exif,
        source_bits: source_bits.or_else(|| u8::try_from(bits).ok()),
        icc_profile,
        itur_2100_transfer,
    })
}

/// Decodes the primary image of `bytes` to the float samples `ImageIO` produced, without colour matching.
///
/// # Errors
///
/// As [`decode_apple_float`], and [`AppleFloatError::UnsupportedLayout`] when `ImageIO` decoded to integers or to a
/// float layout this function does not read.
pub fn decode_apple_float_samples(
    bytes: &[u8],
    max_pixels: u64,
) -> Result<AppleFloatSamples, AppleFloatError> {
    let primary = Primary::open(bytes, max_pixels, false)?;
    // SAFETY: `primary.image` is a valid CGImage and `primary.space` its borrowed colour space; the getters do not
    // transfer ownership.
    let (bits_per_pixel, bytes_per_row, info, components) = unsafe {
        (
            CGImageGetBitsPerPixel(primary.image.0),
            CGImageGetBytesPerRow(primary.image.0),
            CGImageGetBitmapInfo(primary.image.0),
            if primary.space.is_null() {
                0
            } else {
                CGColorSpaceGetNumberOfComponents(primary.space)
            },
        )
    };
    let layout = SampleLayout::new(info, primary.bits, bits_per_pixel, components)?;
    // SAFETY: as above; the provider is borrowed and the copied CFData is owned and released by `Owned`.
    let data = Owned::new(unsafe { CGDataProviderCopyData(CGImageGetDataProvider(primary.image.0)) })
        .ok_or(AppleFloatError::UnsupportedLayout)?;
    // SAFETY: `data` is a valid CFData whose bytes live until it is released at the end of this function.
    let (pointer, length) = unsafe { (CFDataGetBytePtr(data.0), CFDataGetLength(data.0)) };
    let length = usize::try_from(length).map_err(|_| AppleFloatError::UnsupportedLayout)?;
    let needed = bytes_per_row
        .checked_mul(primary.height - 1)
        .and_then(|rows| rows.checked_add(primary.width * bits_per_pixel / 8))
        .ok_or(AppleFloatError::InvalidDimensions)?;
    if pointer.is_null() || length < needed {
        return Err(AppleFloatError::UnsupportedLayout);
    }
    // SAFETY: `pointer` addresses `length` readable bytes owned by `data`, which outlives this slice.
    let bytes = unsafe { std::slice::from_raw_parts(pointer, length) };
    let samples = layout.read(bytes, primary.width, primary.height, bytes_per_row);
    let (icc_profile, _) = colour_space(primary.space);
    Ok(AppleFloatSamples {
        width: u32::try_from(primary.width).map_err(|_| AppleFloatError::InvalidDimensions)?,
        height: u32::try_from(primary.height).map_err(|_| AppleFloatError::InvalidDimensions)?,
        channels: u8::try_from(layout.channels()).map_err(|_| AppleFloatError::UnsupportedLayout)?,
        samples,
        premultiplied: layout.premultiplied,
        orientation_exif: primary.orientation_exif,
        source_bits: primary.source_bits.or_else(|| u8::try_from(primary.bits).ok()),
        icc_profile,
    })
}

/// The primary image of a source, with what both decodes read from it.
struct Primary {
    image: Owned,
    width: usize,
    height: usize,
    bits: usize,
    /// Borrowed from `image`.
    space: CFTypeRef,
    orientation_exif: u8,
    source_bits: Option<u8>,
    /// Keeps the `CGImageSource` alive as long as the image, which `ImageIO` may decode lazily from it.
    _source: (Owned, Owned),
}

impl Primary {
    fn open(bytes: &[u8], max_pixels: u64, to_hdr: bool) -> Result<Self, AppleFloatError> {
        let length = CFIndex::try_from(bytes.len()).map_err(|_| AppleFloatError::InvalidSource)?;
        // SAFETY: the CFData borrows `bytes` (kCFAllocatorNull never frees them); callers release it, inside
        // `Primary`, before they return and while `bytes` is still borrowed.
        let data = Owned::new(unsafe {
            CFDataCreateWithBytesNoCopy(std::ptr::null(), bytes.as_ptr(), length, kCFAllocatorNull)
        })
        .ok_or(AppleFloatError::InvalidSource)?;
        // SAFETY: `data` is a valid CFData; a NULL options dictionary is allowed.
        let source = Owned::new(unsafe { CGImageSourceCreateWithData(data.0, std::ptr::null()) })
            .ok_or(AppleFloatError::InvalidSource)?;
        // SAFETY: `source` is a valid CGImageSource.
        if unsafe { CGImageSourceGetCount(source.0) } == 0 {
            return Err(AppleFloatError::NoImage);
        }
        // SAFETY: as above.
        let index = unsafe { CGImageSourceGetPrimaryImageIndex(source.0) };
        let (declared, orientation_exif, source_bits) = properties(&source, index);
        if let Some((width, height)) = declared {
            check_pixels(width, height, max_pixels)?;
        }
        let options = to_hdr.then(decode_to_hdr_options).flatten();
        let options_pointer = options
            .as_ref()
            .map_or(std::ptr::null(), |dictionary| dictionary.0);
        // SAFETY: `index` is the primary index ImageIO reported for this source; the options are NULL or a valid
        // dictionary kept alive by `options`.
        let image = Owned::new(unsafe { CGImageSourceCreateImageAtIndex(source.0, index, options_pointer) })
            .ok_or(AppleFloatError::NoImage)?;
        // SAFETY: `image` is a valid CGImage; the getters do not transfer ownership.
        let (width, height, bits, space) = unsafe {
            (
                CGImageGetWidth(image.0),
                CGImageGetHeight(image.0),
                CGImageGetBitsPerComponent(image.0),
                CGImageGetColorSpace(image.0),
            )
        };
        check_pixels(width, height, max_pixels)?;
        Ok(Self {
            image,
            width,
            height,
            bits,
            space,
            orientation_exif,
            source_bits,
            _source: (source, data),
        })
    }
}

/// What the auxiliary data of a gain map declares itself to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppleGainMapKind {
    /// ISO 21496-1: `xmp` lists its parameters under `HDRToneMap`.
    Iso,
    /// Apple's own: `xmp` holds `HDRGainMap` properties.
    Apple,
}

/// The gain map of a primary image, as `ImageIO` holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct AppleGainMap {
    pub kind: AppleGainMapKind,
    pub width: u32,
    pub height: u32,
    pub bytes_per_row: usize,
    /// A Core Video pixel format, such as `L008`.
    pub pixel_format: u32,
    pub data: Vec<u8>,
    /// The map's metadata, serialised as XMP.
    pub xmp: Vec<u8>,
    /// Tags 33 and 48 of the image's Apple maker note, for maps that do not state their headroom.
    pub maker_note: Option<(f64, f64)>,
    /// The ICC data of the map's alternate colour space.
    pub alternate_icc: Option<Vec<u8>>,
}

/// The gain map of the primary image of `bytes`, ISO 21496-1 first. `None` when there is none that `ImageIO` hands
/// over with its pixels, or when it exceeds `max_pixels`.
#[must_use]
pub fn apple_gain_map(bytes: &[u8], max_pixels: u64) -> Option<AppleGainMap> {
    let length = CFIndex::try_from(bytes.len()).ok()?;
    // SAFETY: the CFData borrows `bytes` (kCFAllocatorNull never frees them) and is released before this function
    // returns, while `bytes` is still borrowed.
    let data = Owned::new(unsafe {
        CFDataCreateWithBytesNoCopy(std::ptr::null(), bytes.as_ptr(), length, kCFAllocatorNull)
    })?;
    // SAFETY: `data` is a valid CFData; a NULL options dictionary is allowed.
    let source = Owned::new(unsafe { CGImageSourceCreateWithData(data.0, std::ptr::null()) })?;
    // SAFETY: `source` is a valid CGImageSource.
    if unsafe { CGImageSourceGetCount(source.0) } == 0 {
        return None;
    }
    // SAFETY: as above.
    let index = unsafe { CGImageSourceGetPrimaryImageIndex(source.0) };
    // SAFETY: `source` and `index` are valid, the type keys are static CFStrings, and the copied dictionary is
    // owned.
    let (kind, info) = unsafe {
        [
            (AppleGainMapKind::Iso, kCGImageAuxiliaryDataTypeISOGainMap),
            (AppleGainMapKind::Apple, kCGImageAuxiliaryDataTypeHDRGainMap),
        ]
    }
    .into_iter()
    .find_map(|(kind, key)| {
        // SAFETY: as above.
        let info = Owned::new(unsafe { CGImageSourceCopyAuxiliaryDataInfoAtIndex(source.0, index, key) })?;
        Some((kind, info))
    })?;
    // SAFETY: `info` is a valid dictionary and the keys static CFStrings; the values are borrowed from `info`.
    let (pixels, description, metadata, space) = unsafe {
        (
            CFDictionaryGetValue(info.0, kCGImageAuxiliaryDataInfoData),
            CFDictionaryGetValue(info.0, kCGImageAuxiliaryDataInfoDataDescription),
            CFDictionaryGetValue(info.0, kCGImageAuxiliaryDataInfoMetadata),
            CFDictionaryGetValue(info.0, kCGImageAuxiliaryDataInfoColorSpace),
        )
    };
    if pixels.is_null() || description.is_null() {
        return None;
    }
    // SAFETY: the description is a CFDictionary whose number values are read by `number_in`; the keys are static.
    let (width, height, bytes_per_row, pixel_format) = unsafe {
        (
            number_in(description, kCGImagePropertyWidth)?,
            number_in(description, kCGImagePropertyHeight)?,
            number_in(description, kCGImagePropertyBytesPerRow)?,
            number_in(description, kCGImagePropertyPixelFormat)?,
        )
    };
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    check_pixels(width, height, max_pixels).ok()?;
    let xmp = if metadata.is_null() {
        Vec::new()
    } else {
        // SAFETY: `metadata` is a valid CGImageMetadata; the XMP CFData is owned.
        Owned::new(unsafe { CGImageMetadataCreateXMPData(metadata, std::ptr::null()) })
            .map_or_default(|xmp| copy_data(xmp.0))
    };
    Some(AppleGainMap {
        kind,
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        bytes_per_row: usize::try_from(bytes_per_row).ok()?,
        pixel_format: u32::try_from(pixel_format).ok()?,
        data: copy_data(pixels),
        xmp,
        maker_note: maker_note(&source, index),
        alternate_icc: colour_space(space).0,
    })
}

/// An integer value of a `CFDictionary`.
///
/// # Safety
///
/// `dictionary` must be a valid `CFDictionary`, and the value at `key`, when present, a `CFNumber`.
unsafe fn number_in(dictionary: CFTypeRef, key: CFTypeRef) -> Option<i64> {
    // SAFETY: as the caller guarantees; the value is borrowed.
    let value = unsafe { CFDictionaryGetValue(dictionary, key) };
    if value.is_null() {
        return None;
    }
    let mut out = 0_i64;
    // SAFETY: as the caller guarantees; `out` is a valid i64 for kCFNumberSInt64Type.
    let converted = unsafe { CFNumberGetValue(value, CF_NUMBER_SINT64, (&raw mut out).cast()) };
    (converted != 0).then_some(out)
}

/// The bytes of a `CFData`.
fn copy_data(data: CFTypeRef) -> Vec<u8> {
    // SAFETY: `data` is a valid CFData whose bytes live until the copy below.
    let (pointer, length) = unsafe { (CFDataGetBytePtr(data), CFDataGetLength(data)) };
    match usize::try_from(length) {
        // SAFETY: `pointer` addresses `length` readable bytes owned by `data`.
        Ok(length) if !pointer.is_null() => unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec(),
        _ => Vec::new(),
    }
}

/// Tags 33 and 48 of the Apple maker note of the image at `index`.
fn maker_note(source: &Owned, index: usize) -> Option<(f64, f64)> {
    // SAFETY: `source` is valid and `index` in range; the returned dictionary is owned.
    let properties =
        Owned::new(unsafe { CGImageSourceCopyPropertiesAtIndex(source.0, index, std::ptr::null()) })?;
    // SAFETY: `properties` is a valid dictionary and the key a static CFString; the value is borrowed.
    let note = unsafe { CFDictionaryGetValue(properties.0, kCGImagePropertyMakerAppleDictionary) };
    if note.is_null() {
        return None;
    }
    let tag = |name: &str| -> Option<f64> {
        let length = CFIndex::try_from(name.len()).ok()?;
        // SAFETY: `name` is valid UTF-8 of `length` bytes; the created string is owned.
        let key = Owned::new(unsafe {
            CFStringCreateWithBytes(std::ptr::null(), name.as_ptr(), length, CF_STRING_UTF8, 0)
        })?;
        // SAFETY: `note` is a CFDictionary and `key` a valid CFString; the value is borrowed.
        let value = unsafe { CFDictionaryGetValue(note, key.0) };
        if value.is_null() {
            return None;
        }
        let mut out = 0.0_f64;
        // SAFETY: ImageIO stores these rationals as CFNumber; `out` is a valid f64 for kCFNumberFloat64Type.
        let converted = unsafe { CFNumberGetValue(value, CF_NUMBER_FLOAT64, (&raw mut out).cast()) };
        (converted != 0).then_some(out)
    };
    Some((tag("33")?, tag("48")?))
}

/// `{ kCGImageSourceDecodeRequest: kCGImageSourceDecodeToHDR }`.
fn decode_to_hdr_options() -> Option<Owned> {
    // SAFETY: the keys and values are static CFStrings; CFDictionaryCreate copies the pointers it is given, and the
    // type callbacks retain them.
    Owned::new(unsafe {
        let keys = [kCGImageSourceDecodeRequest];
        let values = [kCGImageSourceDecodeToHDR];
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        )
    })
}

/// Where the float samples of one pixel sit in a `CGImage` bitmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SampleLayout {
    /// Bytes per component: 2 (half) or 4.
    width: usize,
    little_endian: bool,
    /// Components of the colour space.
    colour: usize,
    /// Index of alpha within a pixel, when kept.
    alpha: Option<usize>,
    /// Index of the first colour component within a pixel.
    first_colour: usize,
    /// Components stored per pixel, skipped ones included.
    stored: usize,
    premultiplied: bool,
}

impl SampleLayout {
    fn new(info: u32, bits: usize, bits_per_pixel: usize, colour: usize) -> Result<Self, AppleFloatError> {
        if info & FLOAT_COMPONENTS == 0 || !matches!(bits, 16 | 32) || !matches!(colour, 1 | 3) {
            return Err(AppleFloatError::UnsupportedLayout);
        }
        let little_endian = match (info & BYTE_ORDER, bits) {
            (0x1000, 16) | (0x2000, 32) => true,
            (0x3000, 16) | (0x4000, 32) => false,
            _ => return Err(AppleFloatError::UnsupportedLayout),
        };
        // kCGImageAlpha: None 0, PremultipliedLast 1, PremultipliedFirst 2, Last 3, First 4, NoneSkipLast 5,
        // NoneSkipFirst 6.
        let (extra, alpha_first, kept, premultiplied) = match info & ALPHA_INFO {
            0 => (0, false, false, false),
            1 => (1, false, true, true),
            2 => (1, true, true, true),
            3 => (1, false, true, false),
            4 => (1, true, true, false),
            5 => (1, false, false, false),
            6 => (1, true, false, false),
            _ => return Err(AppleFloatError::UnsupportedLayout),
        };
        let stored = colour + extra;
        if bits_per_pixel != stored * bits {
            return Err(AppleFloatError::UnsupportedLayout);
        }
        Ok(Self {
            width: bits / 8,
            little_endian,
            colour,
            alpha: kept.then_some(if alpha_first { 0 } else { colour }),
            first_colour: usize::from(alpha_first),
            stored,
            premultiplied,
        })
    }

    fn channels(&self) -> usize {
        self.colour + usize::from(self.alpha.is_some())
    }

    /// Colour then alpha for each pixel, as f32.
    fn read(&self, bytes: &[u8], width: usize, height: usize, bytes_per_row: usize) -> Vec<f32> {
        let sample = |at: usize| -> f32 {
            let raw = &bytes[at..at + self.width];
            match (self.width, self.little_endian) {
                (2, true) => f16::from_le_bytes([raw[0], raw[1]]).to_f32(),
                (2, false) => f16::from_be_bytes([raw[0], raw[1]]).to_f32(),
                (_, true) => f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
                (_, false) => f32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]),
            }
        };
        let pixel_bytes = self.stored * self.width;
        let mut out = Vec::with_capacity(width * height * self.channels());
        for y in 0..height {
            for x in 0..width {
                let pixel = y * bytes_per_row + x * pixel_bytes;
                for c in 0..self.colour {
                    out.push(sample(pixel + (self.first_colour + c) * self.width));
                }
                if let Some(alpha) = self.alpha {
                    out.push(sample(pixel + alpha * self.width));
                }
            }
        }
        out
    }
}

fn check_pixels(width: usize, height: usize, max_pixels: u64) -> Result<(), AppleFloatError> {
    let pixels = u64::try_from(width)
        .ok()
        .zip(u64::try_from(height).ok())
        .and_then(|(w, h)| w.checked_mul(h))
        .ok_or(AppleFloatError::InvalidDimensions)?;
    if width == 0 || height == 0 {
        return Err(AppleFloatError::InvalidDimensions);
    }
    if pixels > max_pixels {
        return Err(AppleFloatError::PixelLimitExceeded);
    }
    Ok(())
}

/// Declared size, EXIF orientation and depth of the image at `index`.
fn properties(source: &Owned, index: usize) -> (Option<(usize, usize)>, u8, Option<u8>) {
    // SAFETY: `source` is valid and `index` is in range; the returned dictionary is owned and released by `Owned`.
    let Some(dictionary) =
        Owned::new(unsafe { CGImageSourceCopyPropertiesAtIndex(source.0, index, std::ptr::null()) })
    else {
        return (None, 1, None);
    };
    let number = |key: CFTypeRef| -> Option<i64> {
        // SAFETY: `dictionary` is a valid CFDictionary and `key` an ImageIO property key; the value is borrowed.
        let value = unsafe { CFDictionaryGetValue(dictionary.0, key) };
        if value.is_null() {
            return None;
        }
        let mut out = 0_i64;
        // SAFETY: ImageIO stores these properties as CFNumber; `out` is a valid i64 for kCFNumberSInt64Type.
        let converted = unsafe { CFNumberGetValue(value, CF_NUMBER_SINT64, (&raw mut out).cast()) };
        (converted != 0).then_some(out)
    };
    // SAFETY: the ImageIO key constants are valid static CFStrings.
    let (width, height, orientation, depth) = unsafe {
        (
            number(kCGImagePropertyPixelWidth),
            number(kCGImagePropertyPixelHeight),
            number(kCGImagePropertyOrientation),
            number(kCGImagePropertyDepth),
        )
    };
    let declared = width
        .zip(height)
        .and_then(|(w, h)| usize::try_from(w).ok().zip(usize::try_from(h).ok()));
    let orientation = orientation
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| (1..=8).contains(v))
        .unwrap_or(1);
    (declared, orientation, depth.and_then(|v| u8::try_from(v).ok()))
}

/// The colour space's ICC data, and whether it uses a BT.2100 transfer.
fn colour_space(space: CFTypeRef) -> (Option<Vec<u8>>, bool) {
    if space.is_null() {
        return (None, false);
    }
    // SAFETY: `space` is the image's colour space, borrowed for the image's lifetime.
    let hdr = unsafe { CGColorSpaceUsesITUR_2100TF(space) };
    // SAFETY: as above; the copied CFData is owned and released by `Owned`.
    let icc = Owned::new(unsafe { CGColorSpaceCopyICCData(space) }).and_then(|data| {
        // SAFETY: `data` is a valid CFData whose bytes live until it is released, after the copy below.
        let (pointer, length) = unsafe { (CFDataGetBytePtr(data.0), CFDataGetLength(data.0)) };
        let length = usize::try_from(length).ok()?;
        // SAFETY: `pointer` addresses `length` readable bytes owned by `data`.
        (!pointer.is_null() && length > 0)
            .then(|| unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec())
    });
    (icc, hdr)
}

/// Draws `image` into a half-float extended linear Rec.2020 bitmap and returns straight-alpha RGBA.
fn draw(image: &Owned, width: usize, height: usize) -> Result<Vec<u16>, AppleFloatError> {
    let samples = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(CHANNELS))
        .ok_or(AppleFloatError::InvalidDimensions)?;
    let bytes_per_row = width
        .checked_mul(CHANNELS * size_of::<u16>())
        .ok_or(AppleFloatError::InvalidDimensions)?;
    let mut pixels = vec![0_u16; samples];
    // SAFETY: the name is a valid static CFString; the created colour space is owned.
    let space = Owned::new(unsafe { CGColorSpaceCreateWithName(kCGColorSpaceExtendedLinearITUR_2020) })
        .ok_or(AppleFloatError::BitmapUnavailable)?;
    {
        // SAFETY: `pixels` holds `height × bytes_per_row` bytes, 2-byte aligned, and outlives the context, which is
        // released at the end of this block before the buffer is read.
        let context = Owned::new(unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast(),
                width,
                height,
                16,
                bytes_per_row,
                space.0,
                HALF_FLOAT_RGBA,
            )
        })
        .ok_or(AppleFloatError::BitmapUnavailable)?;
        #[allow(
            clippy::cast_precision_loss,
            reason = "dimensions are bounded by the pixel limit, below 2^52"
        )]
        let rect = CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: width as f64,
                height: height as f64,
            },
        };
        // SAFETY: `context` and `image` are valid; drawing writes only inside the bitmap.
        unsafe { CGContextDrawImage(context.0, rect, image.0) };
    }
    unpremultiply(&mut pixels);
    Ok(pixels)
}

/// `CoreGraphics` bitmaps hold premultiplied alpha; the contract wants straight alpha.
fn unpremultiply(pixels: &mut [u16]) {
    for pixel in pixels.as_chunks_mut::<CHANNELS>().0 {
        let alpha = f16::from_bits(pixel[3]).to_f32();
        if alpha > 0.0 && alpha < 1.0 {
            for channel in &mut pixel[..3] {
                *channel = f16::from_f32(f16::from_bits(*channel).to_f32() / alpha).to_bits();
            }
        }
    }
}
