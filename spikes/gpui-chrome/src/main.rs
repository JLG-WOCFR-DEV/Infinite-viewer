use std::time::Instant;

use gpui_kit::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_chrome_spike::Chrome;

fn main() {
    let started = Instant::now();
    // `--measure-startup`: print ms from process start to the first rendered frame, then quit.
    let measure = std::env::args().any(|arg| arg == "--measure-startup");
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_chrome_spike::init(cx);
            cx.set_menus(gpui_chrome_spike::menus());
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let (window, chrome) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Chrome::new(window, cx)),
            )
            .expect("open main window");
            window
                .update(cx, |_, window, cx| {
                    window.set_window_title("Infinite Viewer — spike GPUI");
                    let focus = chrome.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                    if measure {
                        window.on_next_frame(move |_, cx| {
                            println!(
                                "{{\"first_frame_ms\": {:.2}}}",
                                started.elapsed().as_secs_f64() * 1000.0
                            );
                            cx.quit();
                        });
                    }
                })
                .expect("main window is live");
            cx.activate(true);
        });
}

use gpui_kit::Focusable as _;
