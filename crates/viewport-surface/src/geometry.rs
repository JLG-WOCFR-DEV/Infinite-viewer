use serde::Serialize;

/// Largest swap-chain edge the layer configures, in device pixels. wgpu's downlevel texture limit is 8192 and
/// desktop adapters allow 16384; larger windows are clamped rather than failing to configure.
pub const MAX_DEVICE_EDGE: u32 = 16_384;

/// A rectangle in the window's logical (point) space, origin top-left, as GPUI lays it out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LogicalRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl LogicalRect {
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// Swap-chain size for this rectangle at `scale` device pixels per point, at least 1×1.
    #[must_use]
    pub fn device_size(self, scale: f32) -> [u32; 2] {
        [device_px(self.width, scale), device_px(self.height, scale)]
    }

    /// Centre of the rectangle.
    #[must_use]
    pub fn center(self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// Rounds a logical length to device pixels, clamped to [1, [`MAX_DEVICE_EDGE`]]. Non-finite input gives 1.
#[must_use]
pub fn device_px(logical: f32, scale: f32) -> u32 {
    let device = (logical * scale).round();
    if !device.is_finite() || device < 1.0 {
        return 1;
    }
    let clamped = f64::from(device).min(f64::from(MAX_DEVICE_EDGE));
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the value is finite, rounded and clamped to [1, MAX_DEVICE_EDGE]"
    )]
    let pixels = clamped as u32;
    pixels
}
