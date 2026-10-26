//! Platforms without a native layer below the window. The viewport renders inside GPUI in SDR.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::frames::NativeSyncInfo;
use crate::geometry::LogicalRect;
use crate::surface::SurfaceError;
use crate::wgpu;

pub const fn layer_events() -> u64 {
    0
}

pub struct NativeLayer {
    _private: (),
}

impl NativeLayer {
    pub fn create(_window: &(impl HasWindowHandle + HasDisplayHandle)) -> Result<Self, SurfaceError> {
        Err(SurfaceError::Unsupported(std::env::consts::OS.to_owned()))
    }

    pub fn surface_target(&self) -> Result<wgpu::SurfaceTargetUnsafe, SurfaceError> {
        Err(SurfaceError::Unsupported(std::env::consts::OS.to_owned()))
    }

    pub fn sync_frame(&mut self, _rect: LogicalRect, _scale: f32) -> NativeSyncInfo {
        NativeSyncInfo::default()
    }

    pub fn after_present(&mut self) {}

    pub fn set_transactional(&self, _on: bool) {}

    pub fn describe(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
}

#[cfg(feature = "autotest")]
impl NativeLayer {
    pub fn driver(&self) -> Result<Driver, SurfaceError> {
        Err(SurfaceError::Unsupported(std::env::consts::OS.to_owned()))
    }
}

#[cfg(feature = "autotest")]
#[derive(Clone)]
pub struct Driver;

#[cfg(feature = "autotest")]
#[allow(clippy::unused_self, reason = "the same API as the macOS driver")]
impl Driver {
    pub const fn can_post_events() -> bool {
        false
    }

    pub const fn send_synthetic_input(&self, _point: (f32, f32)) -> u64 {
        0
    }

    pub fn hit_test_grid(&self, _rect: LogicalRect) -> crate::platform::HitTestGrid {
        crate::platform::HitTestGrid::default()
    }

    pub const fn set_window_content_size(&self, _width: f64, _height: f64) {}

    pub const fn window_content_size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }

    pub const fn live_resize_drag(
        &self,
        _corner: (f64, f64),
        _delta: (f64, f64),
        _steps: u32,
        _interval: std::time::Duration,
    ) {
    }

    /// Minimising is covered by the manual checks here; the macOS driver refuses it during the scripted run.
    pub const fn refuse_minimise(&self) {}

    pub const fn float_above_others(&self) {}

    pub const fn is_key(&self) -> bool {
        false
    }

    pub const fn occlusion_visible(&self) -> bool {
        true
    }
}
