//! v2 viewport layer (ADR 0035).
//!
//! The engine owns a native surface that the OS composites below the transparent GPUI window. This crate does
//! not depend on GPUI: it takes `raw-window-handle` handles. Phase 1 lot P1.4 brings the platform layers and the
//! colour-space negotiation from the phase 0 surface spike.

pub use raw_window_handle;
/// wgpu pinned to the exact version GPUI renders with on Linux, so an X11 fallback can share its device.
pub use wgpu_v2 as wgpu;

/// Texture format of the working space: linear Rec.2020, unclamped, 1.0 = 203 cd/m².
pub const WORKING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[cfg(test)]
mod tests {
    use super::{WORKING_FORMAT, wgpu};

    #[test]
    fn working_format_keeps_extended_range() {
        assert_eq!(WORKING_FORMAT, wgpu::TextureFormat::Rgba16Float);
        assert!(!WORKING_FORMAT.is_srgb());
    }
}
