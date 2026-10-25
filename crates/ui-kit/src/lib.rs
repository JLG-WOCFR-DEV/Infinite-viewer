//! v2 chrome kit (ADR 0035).
//!
//! Chrome code imports this crate, never `gpui_kit` or `gpui_component` directly. Phase 1 lot P1.5 adds the
//! Quiet Gallery tokens and the accessible constructors; until then this crate only fixes the GPUI surface the
//! application is allowed to use.

pub use gpui_kit::{
    App, AppContext, Application, Bounds, Context, Entity, IntoElement, ParentElement, Render, Styled,
    Window, WindowBounds, WindowOptions, div, px, size,
};

/// Creates the platform application with the bundled default assets.
#[must_use]
pub fn application() -> Application {
    gpui_kit::application().with_assets(gpui_kit::assets::Assets)
}

/// Initialises GPUI Base and GPUI Component. Call once, before opening any window.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
}

/// Opens a window whose root is the GPUI Base `Root`, which popovers, dialogs and notifications need.
///
/// # Errors
///
/// Returns the platform error when the window cannot be created.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<Entity<V>> {
    gpui_kit::open_window(options, cx, build).map(|(_, view)| view)
}
