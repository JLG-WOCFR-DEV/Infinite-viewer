//! v2 chrome kit (ADR 0035).
//!
//! Chrome code imports this crate, never `gpui_kit` or `gpui_component` directly. Phase 1 lot P1.5 adds the
//! Quiet Gallery tokens and the accessible constructors; until then this crate fixes the GPUI surface the
//! application is allowed to use, and owns window creation.

/// GPUI's element traits (`Styled`, `ParentElement`, `InteractiveElement`, `FluentBuilder`, ...).
pub mod prelude {
    pub use gpui_kit::prelude::*;
}

pub use gpui_kit::{
    AnyWindowHandle, App, AppContext, Application, AsyncApp, Bounds, Context, Div, Entity, FocusHandle, Hsla,
    IntoElement, KeyDownEvent, KeyUpEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PinchEvent, Pixels, Point, Render, ScrollWheelEvent, SharedString, Stateful, Styled, TitlebarOptions,
    WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    canvas, div, point, px, relative, rgb, rgba, size, transparent_black,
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

/// Opens a window that hosts the native viewport layer below its content (ADR 0035).
///
/// The window background is transparent and the `Root` paints no theme background, so every region the view
/// leaves unpainted shows the viewport layer. The chrome must paint its own panel backgrounds.
///
/// # Errors
///
/// Returns the platform error when the window cannot be created.
pub fn open_viewport_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<(AnyWindowHandle, Entity<V>)> {
    let options = WindowOptions {
        window_background: WindowBackgroundAppearance::Transparent,
        ..options
    };
    let mut content = None;
    let window = cx.open_window(options, |window, cx| {
        let view = build(window, cx);
        content = Some(view.clone());
        // The Root's own style applies after GPUI Component's theme background, so it can clear it.
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx).bg(transparent_black()))
    })?;
    let view = content.ok_or_else(|| anyhow::anyhow!("the window was opened without building its view"))?;
    Ok((window.into(), view))
}
