//! Shared helpers for the headless UI tests.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Point, Render, TestAppContext, WindowBounds,
    WindowOptions, px, size,
};
use ui_kit::theme::Mode;

/// Initialises ui-kit and opens a window with the GPUI Base root (focus traversal, overlays) around `build`.
pub fn open<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::Context<'_, V>) -> V + 'static,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(|cx| {
        if let Err(error) = ui_kit::init(Mode::Light, cx) {
            panic!("ui-kit init: {error}");
        }
        cx.set_reduce_motion(true);
    });
    let opened = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(800.0), px(600.0)),
            })),
            ..WindowOptions::default()
        };
        ui_kit::open_window(options, cx, |window, cx| cx.new(|cx| build(window, cx)))
    });
    let (window, view) = match opened {
        Ok(opened) => opened,
        Err(error) => panic!("open window: {error}"),
    };
    draw(cx, window);
    (window, view)
}

/// Completes a frame so queries see the current state.
pub fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.run_until_parked();
    let drawn = cx.update_window(window, |_, window, cx| window.render_frame(cx));
    assert!(drawn.is_ok(), "the test window is gone");
}
