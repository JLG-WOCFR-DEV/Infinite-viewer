use std::time::Instant;

use gpui_chrome_spike::Chrome;
use gpui_kit::{
    AnyWindowHandle, AppContext, AsyncApp, Bounds, Entity, Focusable as _, WindowBounds, WindowOptions, px,
    size,
};

fn main() {
    let started = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    // `--measure-startup`: print ms from process start to the first rendered frame, then quit.
    let measure = args.iter().any(|arg| arg == "--measure-startup");
    // `--dump-ax <path>`: write the NSAccessibility tree, Tab focus order and table navigation.
    let dump_ax = args
        .iter()
        .position(|arg| arg == "--dump-ax")
        .and_then(|ix| args.get(ix + 1).cloned());
    let theme_dark = args.iter().any(|arg| arg == "--dark");
    // `--run palette|rename|help`: open a surface at startup (screenshots).
    let run = args
        .iter()
        .position(|arg| arg == "--run")
        .and_then(|ix| args.get(ix + 1).cloned());
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_chrome_spike::init(cx);
            if theme_dark {
                gpui_chrome_spike::theme::toggle(cx);
            }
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
            let focus_chrome = chrome.clone();
            window
                .update(cx, |_, window, cx| {
                    window.set_window_title("Infinite Viewer — spike GPUI");
                    let focus = focus_chrome.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                    use gpui_chrome_spike::actions::*;
                    match run.as_deref() {
                        Some("palette") => window.dispatch_action(Box::new(OpenPalette), cx),
                        Some("help") => window.dispatch_action(Box::new(ShowShortcutHelp), cx),
                        Some("rename") => {
                            window.dispatch_action(Box::new(LastImage), cx);
                            window.dispatch_action(Box::new(RenameSelection), cx);
                        }
                        _ => {}
                    }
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
            if let Some(path) = dump_ax {
                let window: AnyWindowHandle = window;
                cx.spawn(async move |cx| probe(window, chrome, path, cx).await)
                    .detach();
            }
        });
}

#[cfg(not(target_os = "macos"))]
async fn probe(_: AnyWindowHandle, _: Entity<Chrome>, _: String, _: &mut AsyncApp) {}

#[cfg(target_os = "macos")]
async fn probe(window: AnyWindowHandle, chrome: Entity<Chrome>, path: String, cx: &mut AsyncApp) {
    use gpui_chrome_spike::ax_probe;
    use gpui_kit::Keystroke;
    use std::time::Duration;

    let executor = cx.background_executor().clone();
    let wait = |ms| executor.timer(Duration::from_millis(ms));
    wait(800).await;
    // The first NSAccessibility query activates AccessKit; GPUI then rebuilds the tree.
    let before_activation = ax_probe::window_tree(3, 20);
    wait(800).await;
    let tree = ax_probe::window_tree(40, 40);

    let press = |key: &str, cx: &mut AsyncApp| {
        let keystroke = Keystroke::parse(key).expect("valid keystroke");
        window
            .update(cx, |_, window, cx| {
                window.dispatch_keystroke(keystroke, cx);
            })
            .ok();
    };

    let mut focus_order = Vec::new();
    for _ in 0..16 {
        press("tab", cx);
        wait(150).await;
        let gpui_focus = window
            .update(cx, |_, window, cx| chrome.read(cx).describe_focus(window, cx))
            .ok();
        let tree = ax_probe::window_tree(40, 60);
        focus_order.push(serde_json::json!({
            "ns_app_focused": ax_probe::focused(),
            "tree_focused": tree.as_ref().and_then(ax_probe::find_focused),
            "gpui_focus": gpui_focus,
        }));
    }

    // Table: focus it, then arrow down three rows.
    window
        .update(cx, |_, window, cx| {
            let focus = chrome.read(cx).table.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        })
        .ok();
    wait(150).await;
    let mut table_nav = vec![
        ax_probe::window_tree(40, 60)
            .as_ref()
            .and_then(ax_probe::find_focused),
    ];
    for _ in 0..3 {
        press("down", cx);
        wait(150).await;
        let tree = ax_probe::window_tree(40, 60);
        table_nav.push(tree.as_ref().and_then(ax_probe::find_focused));
    }
    let selected_name = chrome.read_with(cx, |chrome, cx| chrome.selected_name(cx));
    let tree_after_nav = ax_probe::window_tree(40, 40);

    let report = serde_json::json!({
        "app_is_active": ax_probe::app_is_active(),
        "before_activation": before_activation,
        "tree": tree,
        "focus_order_after_tab": focus_order,
        "table_navigation": { "focused": table_nav, "selected_name": selected_name },
        "tree_after_table_navigation": tree_after_nav,
    });
    std::fs::write(&path, serde_json::to_string_pretty(&report).unwrap()).expect("write AX dump");
    println!("wrote {path}");
    cx.update(|cx| cx.quit());
}
