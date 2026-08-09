use atlas_color_core::{ColorDescription, PixelFormat};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct DisplayId(pub String);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PixelPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

impl PixelSize {
    /// Validates that a captured frame has non-zero dimensions.
    ///
    /// # Errors
    ///
    /// Returns [`CaptureError::EmptyFrame`] when either dimension is zero.
    pub const fn validate(self) -> Result<Self, CaptureError> {
        if self.width == 0 || self.height == 0 {
            return Err(CaptureError::EmptyFrame);
        }
        Ok(self)
    }

    #[must_use]
    pub fn pixel_count(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PixelRect {
    pub origin: PixelPoint,
    pub size: PixelSize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DisplayDescriptor {
    pub id: DisplayId,
    pub name: String,
    pub desktop_bounds_px: PixelRect,
    pub scale_factor: f64,
    pub hdr_available: bool,
    pub color: ColorDescription,
}

impl DisplayDescriptor {
    /// Validates display bounds, color metadata, and scale factor.
    ///
    /// # Errors
    ///
    /// Returns an error when the display is empty, its color description is invalid, or its scale
    /// factor is non-finite or not positive.
    pub fn validate(self) -> Result<Self, CaptureError> {
        self.desktop_bounds_px.size.validate()?;
        self.color.validate()?;
        if !self.scale_factor.is_finite() || self.scale_factor <= 0.0 {
            return Err(CaptureError::InvalidScaleFactor(self.scale_factor));
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CaptureIntent {
    Sdr,
    HdrCanonical,
    HdrLocal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum CaptureTarget {
    Display {
        display_id: DisplayId,
    },
    Window {
        window_id: String,
    },
    Region {
        display_id: DisplayId,
        rect_px: PixelRect,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRequest {
    pub target: CaptureTarget,
    pub intent: CaptureIntent,
    pub include_cursor: bool,
    pub include_window_shadow: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum FrameStorageDescriptor {
    MacIosurface { surface_id: u32 },
    WindowsD3d11Texture { shared_handle: u64 },
    CpuBuffer { byte_len: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CapturedFrameDescriptor {
    pub frame_id: Uuid,
    pub display_id: DisplayId,
    pub desktop_origin_px: PixelPoint,
    pub size_px: PixelSize,
    pub scale_factor: f64,
    pub pixel_format: PixelFormat,
    pub color: ColorDescription,
    pub bytes_per_row: u64,
    pub storage: FrameStorageDescriptor,
}

impl CapturedFrameDescriptor {
    /// Validates the frame's geometry, color, stride, format, and storage size.
    ///
    /// # Errors
    ///
    /// Returns an error when frame metadata is invalid, arithmetic overflows, storage is too small,
    /// or an HDR frame uses a format without extended range.
    pub fn validate(self) -> Result<Self, CaptureError> {
        self.size_px.validate()?;
        self.color.validate()?;
        if !self.scale_factor.is_finite() || self.scale_factor <= 0.0 {
            return Err(CaptureError::InvalidScaleFactor(self.scale_factor));
        }
        let minimum_row = u64::from(self.size_px.width)
            .checked_mul(u64::from(self.pixel_format.bytes_per_pixel()))
            .ok_or(CaptureError::ByteSizeOverflow)?;
        if self.bytes_per_row < minimum_row {
            return Err(CaptureError::StrideTooSmall {
                minimum: minimum_row,
                received: self.bytes_per_row,
            });
        }
        if self.color.dynamic_range == atlas_color_core::DynamicRange::Hdr
            && !self.pixel_format.preserves_extended_range()
        {
            return Err(CaptureError::HdrRequiresExtendedPixelFormat);
        }
        if let FrameStorageDescriptor::CpuBuffer { byte_len } = self.storage {
            let minimum = self
                .bytes_per_row
                .checked_mul(u64::from(self.size_px.height))
                .ok_or(CaptureError::ByteSizeOverflow)?;
            if byte_len < minimum {
                return Err(CaptureError::BufferTooSmall {
                    minimum,
                    received: byte_len,
                });
            }
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "backend features are independent capability flags serialized across the platform boundary"
)]
pub struct CaptureBackendCapabilities {
    pub display: bool,
    pub window: bool,
    pub region: bool,
    pub hdr_canonical: bool,
    pub hdr_local: bool,
    pub cursor_control: bool,
    pub window_shadow_control: bool,
}

pub trait CaptureBackend {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> CaptureBackendCapabilities;
    /// Enumerates displays visible to the native capture backend.
    ///
    /// # Errors
    ///
    /// Returns [`CaptureError`] when the platform backend is unavailable or enumeration fails.
    fn enumerate_displays(&self) -> Result<Vec<DisplayDescriptor>, CaptureError>;
}

#[derive(Debug, Error, Clone, PartialEq)]
pub enum CaptureError {
    #[error("capture frame dimensions must be non-zero")]
    EmptyFrame,
    #[error("display scale factor must be finite and positive, received {0}")]
    InvalidScaleFactor(f64),
    #[error("capture byte size overflow")]
    ByteSizeOverflow,
    #[error("frame stride is too small: minimum {minimum}, received {received}")]
    StrideTooSmall { minimum: u64, received: u64 },
    #[error("CPU frame buffer is too small: minimum {minimum}, received {received}")]
    BufferTooSmall { minimum: u64, received: u64 },
    #[error("HDR capture requires an extended-range pixel format")]
    HdrRequiresExtendedPixelFormat,
    #[error("color description is invalid: {0}")]
    Color(String),
    #[error("capture backend is unavailable: {0}")]
    BackendUnavailable(String),
}

impl From<atlas_color_core::ColorError> for CaptureError {
    fn from(error: atlas_color_core::ColorError) -> Self {
        Self::Color(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use atlas_color_core::{ColorDescription, PixelFormat};
    use uuid::Uuid;

    use super::{
        CaptureError, CapturedFrameDescriptor, DisplayId, FrameStorageDescriptor, PixelPoint, PixelSize,
    };

    #[test]
    fn hdr_frame_requires_fp16_storage() {
        let frame = CapturedFrameDescriptor {
            frame_id: Uuid::new_v4(),
            display_id: DisplayId("display-1".to_owned()),
            desktop_origin_px: PixelPoint { x: 0, y: 0 },
            size_px: PixelSize {
                width: 3_840,
                height: 2_160,
            },
            scale_factor: 2.0,
            pixel_format: PixelFormat::Rgba8UnormSrgb,
            color: ColorDescription::extended_srgb_linear(80.0, 4.0),
            bytes_per_row: 3_840 * 4,
            storage: FrameStorageDescriptor::CpuBuffer {
                byte_len: 3_840 * 2_160 * 4,
            },
        };
        assert!(matches!(
            frame.validate(),
            Err(CaptureError::HdrRequiresExtendedPixelFormat)
        ));
    }

    #[test]
    fn rgba16f_4k_frame_accepts_8_bytes_per_pixel() -> Result<(), CaptureError> {
        let row = 3_840_u64 * 8;
        let frame = CapturedFrameDescriptor {
            frame_id: Uuid::new_v4(),
            display_id: DisplayId("display-1".to_owned()),
            desktop_origin_px: PixelPoint { x: -1_920, y: 0 },
            size_px: PixelSize {
                width: 3_840,
                height: 2_160,
            },
            scale_factor: 2.0,
            pixel_format: PixelFormat::Rgba16Float,
            color: ColorDescription::extended_srgb_linear(80.0, 4.0),
            bytes_per_row: row,
            storage: FrameStorageDescriptor::CpuBuffer {
                byte_len: row * 2_160,
            },
        };
        frame.validate()?;
        Ok(())
    }
}
