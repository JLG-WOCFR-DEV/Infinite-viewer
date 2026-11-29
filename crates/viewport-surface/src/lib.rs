//! v2 viewport layer (ADR 0035).
//!
//! The engine owns a native surface that the OS composites below the transparent GPUI window, and that receives no
//! input: a sibling `CAMetalLayer` on macOS, a non-topmost `DirectComposition` visual on Windows, a `wl_subsurface` on
//! Wayland. X11 and other platforms report [`SurfaceError::Unsupported`]; the caller then renders in SDR inside GPUI.
//!
//! The surface negotiates `Rgba16Float` with an extended or HDR colour space where offered (see [`negotiate`]), and
//! presents in two modes ([`PresentMode`]): transactional presents for geometry changes, driven from GPUI's paint,
//! and asynchronous presents for content, driven by the engine.
//!
//! This crate does not depend on GPUI: it takes `raw-window-handle` handles.

mod calibration;
mod frames;
mod geometry;
mod negotiation;
mod platform;
mod surface;

pub use calibration::{CalibrationPattern, ReadbackReport, analyse, shader_mode};
pub use frames::{
    Distribution, FrameRecord, NativeSyncInfo, PhaseSummary, PresentMode, distribution, summarise,
};
pub use geometry::{LogicalRect, MAX_DEVICE_EDGE, device_px};
pub use negotiation::{DisplayHeadroom, PREFERRED_HDR_COLOR_SPACES, SurfaceChoice, negotiate};
#[cfg(all(feature = "autotest", target_os = "macos"))]
pub use platform::{AxFocus, AxNode};
#[cfg(feature = "autotest")]
pub use platform::{Driver, HitTestGrid, display_inventory};
pub use platform::{NativeLayer, forward_accessibility_focus, layer_events, reduce_motion};
pub use raw_window_handle;
pub use surface::{
    DrawFrame, FrameTarget, ReadbackError, Snapshot, Staging, SurfaceError, SurfaceReport, ViewportSurface,
    copy_to_buffer, read_staging,
};
/// wgpu pinned to the exact version GPUI renders with on Linux, so an X11 fallback can share its device.
pub use wgpu_v2 as wgpu;

/// Texture format of the working space: linear Rec.2020, unclamped, 1.0 = 203 cd/m².
pub const WORKING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
