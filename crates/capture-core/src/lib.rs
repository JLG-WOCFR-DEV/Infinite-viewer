use std::fmt;

use atlas_color_core::{ColorDescription, DynamicRange, PixelFormat};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Maximum width or height accepted by the Capture 0.1 pipeline.
pub const MAX_CAPTURE_DIMENSION: u32 = 32_768;
/// Maximum number of pixels accepted before allocating a captured frame.
pub const MAX_CAPTURE_PIXELS: u64 = 268_435_456;
/// Maximum byte length retained by one in-process captured-frame lease.
pub const MAX_CAPTURE_BYTES: u64 = 1_073_741_824;

macro_rules! opaque_uuid {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
        #[serde(transparent)]
        pub struct $name(Uuid);

        impl $name {
            #[must_use]
            pub const fn new(value: Uuid) -> Self {
                Self(value)
            }

            #[must_use]
            pub const fn value(self) -> Uuid {
                self.0
            }

            const fn validate(self) -> Result<Self, CaptureError> {
                if self.0.is_nil() {
                    return Err(CaptureError::InvalidOpaqueIdentifier);
                }
                Ok(self)
            }
        }
    };
}

opaque_uuid!(CaptureId);
opaque_uuid!(SourceGeneration);
opaque_uuid!(DisplayId);
opaque_uuid!(WindowId);

/// A point in the physical-pixel coordinate space of the complete virtual desktop.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopPhysicalPoint {
    pub x: i32,
    pub y: i32,
}

/// A bounded size in physical pixels.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

impl PhysicalSize {
    /// Validates non-zero dimensions and the global Capture 0.1 resource limits.
    ///
    /// # Errors
    ///
    /// Returns a typed error for an empty, oversized, or overflowing frame.
    pub fn validate(self) -> Result<Self, CaptureError> {
        if self.width == 0 || self.height == 0 {
            return Err(CaptureError::EmptyFrame);
        }
        if self.width > MAX_CAPTURE_DIMENSION || self.height > MAX_CAPTURE_DIMENSION {
            return Err(CaptureError::DimensionLimitExceeded);
        }
        if self.pixel_count() > MAX_CAPTURE_PIXELS {
            return Err(CaptureError::PixelLimitExceeded);
        }
        Ok(self)
    }

    #[must_use]
    pub fn pixel_count(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// Bounds in the physical-pixel coordinate space of the complete virtual desktop.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopPhysicalRect {
    pub origin: DesktopPhysicalPoint,
    pub size: PhysicalSize,
}

/// A point in physical pixels relative to one display's top-left capture origin.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayLocalPhysicalPoint {
    pub x: u32,
    pub y: u32,
}

/// A mono-display region in display-local physical pixels.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayLocalPhysicalRect {
    pub origin: DisplayLocalPhysicalPoint,
    pub size: PhysicalSize,
}

impl DisplayLocalPhysicalRect {
    /// Validates the region and proves that it is entirely contained by one display.
    ///
    /// # Errors
    ///
    /// Returns a typed bounds or overflow error instead of composing across displays.
    pub fn validate_within(self, display_size: PhysicalSize) -> Result<Self, CaptureError> {
        let size = self.size.validate()?;
        let display_size = display_size.validate()?;
        let Some(max_x) = self.origin.x.checked_add(size.width) else {
            return Err(CaptureError::CoordinateOverflow);
        };
        let Some(max_y) = self.origin.y.checked_add(size.height) else {
            return Err(CaptureError::CoordinateOverflow);
        };
        if max_x > display_size.width || max_y > display_size.height {
            return Err(CaptureError::RegionOutsideDisplay);
        }
        Ok(self)
    }
}

/// Exact display scale represented without floating-point NaN or infinity.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayScale {
    pub numerator: u32,
    pub denominator: u32,
}

impl DisplayScale {
    /// Validates a positive, bounded scale ratio.
    ///
    /// # Errors
    ///
    /// Returns [`CaptureError::InvalidScaleFactor`] for zero or implausible ratios.
    pub fn validate(self) -> Result<Self, CaptureError> {
        if self.numerator == 0 || self.denominator == 0 {
            return Err(CaptureError::InvalidScaleFactor);
        }
        let scaled_numerator = u64::from(self.numerator) * 4;
        let scaled_denominator = u64::from(self.denominator);
        if scaled_numerator < scaled_denominator
            || u64::from(self.numerator) > u64::from(self.denominator) * 8
        {
            return Err(CaptureError::InvalidScaleFactor);
        }
        Ok(self)
    }

    #[must_use]
    pub fn as_f64(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }
}

/// A display snapshot scoped to one native source-generation registry.
#[derive(Debug, Clone, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayDescriptor {
    pub id: DisplayId,
    pub generation: SourceGeneration,
    pub ordinal: u16,
    pub desktop_bounds_px: DesktopPhysicalRect,
    pub scale: DisplayScale,
    pub hdr_available: bool,
    pub color: ColorDescription,
}

impl DisplayDescriptor {
    /// Validates the opaque identity, bounds, scale, and color metadata.
    ///
    /// # Errors
    ///
    /// Returns a typed validation error without retaining a native display name or identifier.
    pub fn validate(self) -> Result<Self, CaptureError> {
        self.id.validate()?;
        self.generation.validate()?;
        self.desktop_bounds_px.size.validate()?;
        self.scale.validate()?;
        self.color
            .validate()
            .map_err(|_| CaptureError::InvalidColorDescription)?;
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CaptureIntent {
    Sdr,
    HdrCanonical,
    HdrLocal,
}

/// A target capability issued by a fresh native source registry.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type", deny_unknown_fields)]
pub enum CaptureTarget {
    Display {
        display_id: DisplayId,
    },
    Window {
        window_id: WindowId,
    },
    Region {
        display_id: DisplayId,
        rect_px: DisplayLocalPhysicalRect,
    },
}

/// A path-free request passed only to the native Capture runtime.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CaptureRequest {
    pub capture_id: CaptureId,
    pub source_generation: SourceGeneration,
    pub target: CaptureTarget,
    pub intent: CaptureIntent,
    pub include_cursor: bool,
    pub include_window_shadow: bool,
}

impl CaptureRequest {
    /// Validates opaque IDs and target-local resource limits.
    ///
    /// # Errors
    ///
    /// Returns a typed error for invalid identities or region geometry.
    pub fn validate(self) -> Result<Self, CaptureError> {
        self.capture_id.validate()?;
        self.source_generation.validate()?;
        match self.target {
            CaptureTarget::Display { display_id } => {
                display_id.validate()?;
            }
            CaptureTarget::Window { window_id } => {
                window_id.validate()?;
            }
            CaptureTarget::Region { display_id, rect_px } => {
                display_id.validate()?;
                rect_px.size.validate()?;
            }
        }
        Ok(self)
    }

    /// Restricts the first product slice to explicit SDR capture.
    ///
    /// # Errors
    ///
    /// Returns [`CaptureError::UnsupportedIntent`] for HDR requests until the native HDR gate.
    pub fn validate_for_sdr_0_1(self) -> Result<Self, CaptureError> {
        let request = self.validate()?;
        if !matches!(request.intent, CaptureIntent::Sdr) {
            return Err(CaptureError::UnsupportedIntent);
        }
        Ok(request)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AlphaMode {
    Premultiplied,
    Straight,
    Opaque,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameOrientation {
    TopDown,
    BottomUp,
}

/// Safe frame metadata. Native surfaces, D3D handles, and pixel bytes are deliberately absent.
#[derive(Debug, Clone, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapturedFrameDescriptor {
    pub capture_id: CaptureId,
    pub frame_id: Uuid,
    pub source_generation: SourceGeneration,
    pub desktop_origin_px: DesktopPhysicalPoint,
    pub size_px: PhysicalSize,
    pub scale: DisplayScale,
    pub pixel_format: PixelFormat,
    pub alpha_mode: AlphaMode,
    pub orientation: FrameOrientation,
    pub color: ColorDescription,
    pub bytes_per_row: u64,
}

impl CapturedFrameDescriptor {
    /// Validates identity, geometry, color, stride, and byte-size limits.
    ///
    /// # Errors
    ///
    /// Returns a typed error before a frame lease allocates or retains pixels.
    pub fn validate(self) -> Result<Self, CaptureError> {
        self.capture_id.validate()?;
        self.source_generation.validate()?;
        if self.frame_id.is_nil() {
            return Err(CaptureError::InvalidOpaqueIdentifier);
        }
        self.size_px.validate()?;
        self.scale.validate()?;
        self.color
            .validate()
            .map_err(|_| CaptureError::InvalidColorDescription)?;
        let minimum_row = u64::from(self.size_px.width)
            .checked_mul(u64::from(self.pixel_format.bytes_per_pixel()))
            .ok_or(CaptureError::ByteSizeOverflow)?;
        if self.bytes_per_row < minimum_row {
            return Err(CaptureError::StrideTooSmall);
        }
        let byte_len = self
            .bytes_per_row
            .checked_mul(u64::from(self.size_px.height))
            .ok_or(CaptureError::ByteSizeOverflow)?;
        if byte_len > MAX_CAPTURE_BYTES {
            return Err(CaptureError::ByteLimitExceeded);
        }
        if self.color.dynamic_range == DynamicRange::Hdr && !self.pixel_format.preserves_extended_range() {
            return Err(CaptureError::HdrRequiresExtendedPixelFormat);
        }
        if self.color.dynamic_range == DynamicRange::Sdr
            && !matches!(
                self.pixel_format,
                PixelFormat::Bgra8UnormSrgb | PixelFormat::Rgba8UnormSrgb
            )
        {
            return Err(CaptureError::UnsupportedPixelFormat);
        }
        Ok(self)
    }

    /// Computes the exact padded byte length required by this descriptor.
    ///
    /// # Errors
    ///
    /// Returns an overflow error for malformed, unvalidated metadata.
    pub fn byte_len(&self) -> Result<u64, CaptureError> {
        self.bytes_per_row
            .checked_mul(u64::from(self.size_px.height))
            .ok_or(CaptureError::ByteSizeOverflow)
    }
}

/// An owned in-process frame. It is intentionally neither cloneable nor serializable.
pub struct CapturedFrameLease {
    descriptor: CapturedFrameDescriptor,
    pixels: Box<[u8]>,
}

impl CapturedFrameLease {
    /// Creates a bounded lease whose byte length exactly matches the padded frame descriptor.
    ///
    /// # Errors
    ///
    /// Returns a typed error before retaining malformed or oversized pixel storage.
    pub fn new(descriptor: CapturedFrameDescriptor, pixels: Box<[u8]>) -> Result<Self, CaptureError> {
        let descriptor = descriptor.validate()?;
        let expected = descriptor.byte_len()?;
        let received = u64::try_from(pixels.len()).map_err(|_| CaptureError::ByteSizeOverflow)?;
        if expected != received {
            return Err(CaptureError::BufferSizeMismatch);
        }
        Ok(Self { descriptor, pixels })
    }

    #[must_use]
    pub const fn descriptor(&self) -> &CapturedFrameDescriptor {
        &self.descriptor
    }

    /// Provides pixels only to native in-process encoders and clipboard adapters.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    #[must_use]
    pub fn into_parts(self) -> (CapturedFrameDescriptor, Box<[u8]>) {
        (self.descriptor, self.pixels)
    }
}

impl fmt::Debug for CapturedFrameLease {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CapturedFrameLease")
            .field("descriptor", &self.descriptor)
            .field("pixels", &format_args!("[redacted; {} bytes]", self.pixels.len()))
            .finish()
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CapturePermissionState {
    Unknown,
    Required,
    Granted,
    Denied,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "backend features are independent capability flags"
)]
pub struct CaptureBackendCapabilities {
    pub display: bool,
    pub window: bool,
    pub region: bool,
    pub cursor_control: bool,
    pub window_shadow_control: bool,
}

/// Platform leaf contract. Implementations run on the dedicated Capture runtime owner thread.
pub trait CaptureBackend {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> CaptureBackendCapabilities;
    fn permission_state(&self) -> CapturePermissionState;

    /// Enumerates an opaque, generation-scoped display snapshot.
    ///
    /// # Errors
    ///
    /// Returns a redacted platform error without exposing display names or native identifiers.
    fn enumerate_displays(&self) -> Result<Vec<DisplayDescriptor>, CaptureError>;

    /// Captures one frame into a non-serializable in-process lease.
    ///
    /// # Errors
    ///
    /// Returns a redacted platform, permission, cancellation, or resource error.
    fn capture(&mut self, request: &CaptureRequest) -> Result<CapturedFrameLease, CaptureError>;
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum CaptureError {
    #[error("capture permission is required")]
    PermissionRequired,
    #[error("capture permission was denied")]
    PermissionDenied,
    #[error("capture was cancelled")]
    Cancelled,
    #[error("capture runtime is busy")]
    Busy,
    #[error("capture source is unavailable")]
    SourceUnavailable,
    #[error("capture source changed")]
    SourceChanged,
    #[error("capture target is unsupported")]
    Unsupported,
    #[error("capture intent is unsupported")]
    UnsupportedIntent,
    #[error("capture pixel format is unsupported")]
    UnsupportedPixelFormat,
    #[error("capture frame dimensions must be non-zero")]
    EmptyFrame,
    #[error("capture dimension limit exceeded")]
    DimensionLimitExceeded,
    #[error("capture pixel limit exceeded")]
    PixelLimitExceeded,
    #[error("capture byte limit exceeded")]
    ByteLimitExceeded,
    #[error("capture byte size overflow")]
    ByteSizeOverflow,
    #[error("capture frame stride is too small")]
    StrideTooSmall,
    #[error("capture frame storage size does not match its descriptor")]
    BufferSizeMismatch,
    #[error("capture coordinate overflow")]
    CoordinateOverflow,
    #[error("capture region is outside its display")]
    RegionOutsideDisplay,
    #[error("capture scale factor is invalid")]
    InvalidScaleFactor,
    #[error("capture opaque identifier is invalid")]
    InvalidOpaqueIdentifier,
    #[error("capture color description is invalid")]
    InvalidColorDescription,
    #[error("HDR capture requires an extended-range pixel format")]
    HdrRequiresExtendedPixelFormat,
    #[error("capture resource limit reached")]
    ResourceLimit,
    #[error("capture backend is unavailable")]
    BackendUnavailable,
    #[error("capture backend failed")]
    Internal,
}

#[cfg(test)]
mod tests {
    use atlas_color_core::{ColorDescription, ColorPrimaries, DynamicRange, TransferFunction};
    use serde_json::{Value, json};

    use super::*;

    fn sdr_color() -> ColorDescription {
        ColorDescription {
            primaries: ColorPrimaries::Srgb,
            transfer: TransferFunction::Srgb,
            dynamic_range: DynamicRange::Sdr,
            reference_white_nits: None,
            maximum_luminance_nits: None,
            hdr_headroom: None,
        }
    }

    fn frame_descriptor() -> CapturedFrameDescriptor {
        CapturedFrameDescriptor {
            capture_id: CaptureId::new(Uuid::new_v4()),
            frame_id: Uuid::new_v4(),
            source_generation: SourceGeneration::new(Uuid::new_v4()),
            desktop_origin_px: DesktopPhysicalPoint { x: -1_920, y: 0 },
            size_px: PhysicalSize { width: 16, height: 8 },
            scale: DisplayScale {
                numerator: 2,
                denominator: 1,
            },
            pixel_format: PixelFormat::Bgra8UnormSrgb,
            alpha_mode: AlphaMode::Premultiplied,
            orientation: FrameOrientation::TopDown,
            color: sdr_color(),
            bytes_per_row: 64,
        }
    }

    fn assert_no_native_transport_fields(value: &Value) {
        match value {
            Value::Object(fields) => {
                for (field, nested) in fields {
                    let normalized = field.to_ascii_lowercase();
                    for forbidden in ["pixels", "base64", "surface", "sharedhandle", "d3d"] {
                        assert!(
                            !normalized.contains(forbidden),
                            "descriptor leaked native transport field {field}"
                        );
                    }
                    assert_no_native_transport_fields(nested);
                }
            }
            Value::Array(items) => {
                for item in items {
                    assert_no_native_transport_fields(item);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    #[test]
    fn negative_desktop_origins_and_mono_display_regions_are_explicit() -> Result<(), CaptureError> {
        let display = DisplayDescriptor {
            id: DisplayId::new(Uuid::new_v4()),
            generation: SourceGeneration::new(Uuid::new_v4()),
            ordinal: 2,
            desktop_bounds_px: DesktopPhysicalRect {
                origin: DesktopPhysicalPoint { x: -2_560, y: -200 },
                size: PhysicalSize {
                    width: 2_560,
                    height: 1_440,
                },
            },
            scale: DisplayScale {
                numerator: 5,
                denominator: 4,
            },
            hdr_available: false,
            color: sdr_color(),
        }
        .validate()?;
        assert_eq!(display.desktop_bounds_px.origin.x, -2_560);
        DisplayLocalPhysicalRect {
            origin: DisplayLocalPhysicalPoint { x: 2_000, y: 1_000 },
            size: PhysicalSize {
                width: 560,
                height: 440,
            },
        }
        .validate_within(display.desktop_bounds_px.size)?;
        assert_eq!(
            DisplayLocalPhysicalRect {
                origin: DisplayLocalPhysicalPoint { x: 2_001, y: 1_000 },
                size: PhysicalSize {
                    width: 560,
                    height: 440,
                },
            }
            .validate_within(display.desktop_bounds_px.size),
            Err(CaptureError::RegionOutsideDisplay)
        );
        Ok(())
    }

    #[test]
    fn geometry_and_frame_allocations_are_bounded_before_storage() {
        assert_eq!(
            PhysicalSize {
                width: MAX_CAPTURE_DIMENSION + 1,
                height: 1,
            }
            .validate(),
            Err(CaptureError::DimensionLimitExceeded)
        );
        let mut descriptor = frame_descriptor();
        descriptor.bytes_per_row = 63;
        assert_eq!(descriptor.validate(), Err(CaptureError::StrideTooSmall));
    }

    #[test]
    fn captured_pixels_are_owned_redacted_and_not_in_the_descriptor_transport()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut descriptor = frame_descriptor().validate()?;
        descriptor.capture_id = CaptureId::new(Uuid::parse_str("d3d00000-0000-4000-8000-000000000001")?);
        let lease = CapturedFrameLease::new(descriptor.clone(), vec![7; 512].into_boxed_slice())?;
        let debug = format!("{lease:?}");
        assert!(debug.contains("[redacted; 512 bytes]"));
        assert!(!debug.contains("7, 7"));
        let encoded = serde_json::to_value(&descriptor)?;
        assert_no_native_transport_fields(&encoded);
        assert!(serde_json::to_string(&encoded)?.contains("d3d"));
        Ok(())
    }

    #[test]
    fn lease_requires_the_exact_padded_byte_length() {
        let descriptor = frame_descriptor();
        assert!(matches!(
            CapturedFrameLease::new(descriptor, vec![0; 511].into_boxed_slice()),
            Err(CaptureError::BufferSizeMismatch)
        ));
    }

    #[test]
    fn hdr_frame_requires_extended_range_storage() {
        let mut descriptor = frame_descriptor();
        descriptor.color = ColorDescription::extended_srgb_linear(80.0, 4.0);
        assert_eq!(
            descriptor.validate(),
            Err(CaptureError::HdrRequiresExtendedPixelFormat)
        );
    }

    #[test]
    fn capture_request_is_strict_and_the_first_slice_is_sdr_only() -> Result<(), Box<dyn std::error::Error>> {
        let request = CaptureRequest {
            capture_id: CaptureId::new(Uuid::new_v4()),
            source_generation: SourceGeneration::new(Uuid::new_v4()),
            target: CaptureTarget::Display {
                display_id: DisplayId::new(Uuid::new_v4()),
            },
            intent: CaptureIntent::Sdr,
            include_cursor: true,
            include_window_shadow: false,
        };
        request.clone().validate_for_sdr_0_1()?;
        let mut encoded = serde_json::to_value(request.clone())?;
        encoded
            .as_object_mut()
            .ok_or("request must serialize as an object")?
            .insert("nativeHandle".to_owned(), json!(42));
        assert!(serde_json::from_value::<CaptureRequest>(encoded).is_err());
        assert_eq!(
            CaptureRequest {
                intent: CaptureIntent::HdrCanonical,
                ..request
            }
            .validate_for_sdr_0_1(),
            Err(CaptureError::UnsupportedIntent)
        );
        Ok(())
    }
}
