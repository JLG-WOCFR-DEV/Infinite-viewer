//! One native layer per OS, each with the same small API:
//!
//! - `NativeLayer::create(window)` places an input-less layer below the window's content;
//! - `surface_target()` hands it to wgpu;
//! - `sync_frame(rect, scale)` moves it to the laid-out viewport;
//! - `after_present()` flushes platform state;
//! - `set_transactional(on)` switches between the two present modes;
//! - `describe()` reports the native structure for evidence;
//! - `layer_events()` counts input the layer received, which must stay zero.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(feature = "autotest", target_os = "macos"))]
mod macos_accessibility;
#[cfg(target_os = "macos")]
mod macos_focus;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::{NativeLayer, layer_events};
#[cfg(target_os = "macos")]
pub use macos::{NativeLayer, layer_events};
#[cfg(target_os = "macos")]
pub use macos_focus::forward_accessibility_focus;

/// Whether the person asked the system to reduce motion (macOS: Accessibility > Display > Reduce motion). Cheap
/// enough to read on every poll, so that a change made during the session is followed.
#[cfg(target_os = "macos")]
#[must_use]
pub fn reduce_motion() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Whether the person asked the system to reduce motion; not read yet outside macOS.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub const fn reduce_motion() -> bool {
    false
}

/// Routes the application's focused accessibility element to the content view; only macOS needs it.
#[cfg(not(target_os = "macos"))]
pub const fn forward_accessibility_focus(_window_classes: &[&str]) {}
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub use unsupported::{NativeLayer, layer_events};
#[cfg(windows)]
pub use windows::{NativeLayer, layer_events};

#[cfg(all(feature = "autotest", target_os = "linux"))]
pub use linux::Driver;
#[cfg(all(feature = "autotest", target_os = "macos"))]
pub use macos::{Driver, display_inventory};
#[cfg(all(feature = "autotest", target_os = "macos"))]
pub use macos_accessibility::{AxFocus, AxNode};
#[cfg(all(
    feature = "autotest",
    not(any(target_os = "macos", target_os = "linux", windows))
))]
pub use unsupported::Driver;
#[cfg(all(feature = "autotest", windows))]
pub use windows::Driver;

/// Connected displays and their EDR figures (macOS), for the machine identity of reports.
#[cfg(all(feature = "autotest", not(target_os = "macos")))]
#[must_use]
pub const fn display_inventory() -> serde_json::Value {
    serde_json::Value::Null
}

/// Result of hit-testing a grid of points over the viewport.
#[cfg(feature = "autotest")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct HitTestGrid {
    /// Points the window system delivers to GPUI's view.
    pub gpui: u32,
    /// Points it delivers to the viewport layer. Must be zero.
    pub layer: u32,
    pub other: u32,
}
