//! Infinite Viewer v2 entry point. Phase 1 lot P1.6 builds the chrome and hosts the viewport layer; this
//! skeleton only proves that the pinned GPUI stack opens a window.

use ui_kit::{
    App, AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _, Window,
    WindowBounds, WindowOptions, div, px, size,
};

struct Shell;

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child("Infinite Viewer")
    }
}

fn open_main_window(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..WindowOptions::default()
    };
    if let Err(error) = ui_kit::open_window(options, cx, |_, cx| cx.new(|_| Shell)) {
        tracing::error!(%error, "cannot open the main window");
        cx.quit();
        return;
    }
    cx.activate(true);
}

fn main() {
    // P1.6 replaces this with the rotating log file under the v2 data directory.
    tracing_subscriber::fmt().with_writer(std::io::stderr).init();
    ui_kit::application().run(|cx| {
        ui_kit::init(cx);
        open_main_window(cx);
    });
}
