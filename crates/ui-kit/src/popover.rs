//! Popovers over the viewport. `WindowKind::AnchoredPopup` is not implemented on macOS at the pinned GPUI revision,
//! so a popover is a `WindowKind::PopUp` window positioned in screen coordinates (ADR 0035). It floats above the
//! native viewport layer on every platform, which an in-window overlay could not guarantee.

use gpui_kit::{
    App, Bounds, Entity, Pixels, Point, Render, Size, Window, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};

/// Window options for a popover at `origin` (screen coordinates) with `size`. It does not take focus unless
/// `focus` is set, and its transparent background lets the content draw rounded corners.
#[must_use]
pub fn popover_options(origin: Point<Pixels>, size: Size<Pixels>, focus: bool) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, size))),
        titlebar: None,
        focus,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        is_movable: false,
        ..WindowOptions::default()
    }
}

/// Screen origin of a popover placed at `offset` inside `anchor`, a rectangle in `window`'s coordinates.
#[must_use]
pub fn anchored_origin(window: &Window, anchor: Bounds<Pixels>, offset: Point<Pixels>) -> Point<Pixels> {
    window.bounds().origin + anchor.origin + offset
}

/// Opens a popover window.
///
/// # Errors
///
/// Returns the platform error when the window cannot be created.
pub fn open_popover<V: Render>(
    cx: &mut App,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<WindowHandle<V>> {
    cx.open_window(options, build)
}
