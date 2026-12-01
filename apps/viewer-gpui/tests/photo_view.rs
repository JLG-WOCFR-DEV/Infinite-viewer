//! The camera from the chrome's side (lot A4), without a window server and with the real decode worker: commands,
//! the double-click and the scroll reach the engine's view, and the status bar shows the zoom it reports.
//! Shared memory is POSIX only for now (`media-transport`), hence Unix only.
#![cfg(unix)]
#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use infinite_viewer_gpui::keymap::{ActualSize, FitPhoto, ToggleFit, ZoomIn, ZoomOut};
use infinite_viewer_gpui::shell::{Shell, ShellOptions};
use ui_kit::AppContext as _;
use ui_kit::gpui::{self, ScrollDelta};
use ui_kit::testing::{TestAppContext, TestWindowExt as _};
use ui_kit::{AnyWindowHandle, Entity, point, px, size};

fn temporary() -> tempfile::TempDir {
    match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("tempdir: {error}"),
    }
}

/// A window whose viewport, beside the 240 px sidebar, is narrower than the 256 px photo even on a display of
/// scale 2, which is what the test platform gives.
const NARROW: ui_kit::Size<ui_kit::Pixels> = size(px(340.0), px(400.0));
const NARROWER: ui_kit::Size<ui_kit::Pixels> = size(px(320.0), px(400.0));

/// The viewport's width in physical pixels, which is what 100 % counts.
fn physical_width(cx: &mut TestAppContext, window: AnyWindowHandle, shell: &Entity<Shell>) -> f32 {
    let scale = cx.update_window(window, |_, window, _| window.scale_factor());
    let width = shell.read_with(cx, |shell, _| {
        shell.host.bounds().map(|bounds| f32::from(bounds.size.width))
    });
    match (scale, width) {
        (Ok(scale), Some(width)) => width * scale,
        _ => panic!("the viewport was painted"),
    }
}

/// The status bar's zoom item, once the frames have settled: a window resize changes the view while the viewport
/// is painted, and the chrome shows the new zoom on the frame after.
fn zoom(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<String> {
    support::draw(cx, window);
    support::draw(cx, window);
    cx.update_window(window, |_, window, _| {
        window
            .try_find("status-zoom")
            .and_then(|item| item.label().map(ToOwned::to_owned))
    })
    .ok()
    .flatten()
}

/// A shell on the real worker showing the 256 × 48 AVIF fixture.
fn shell_with_a_photo(
    cx: &mut TestAppContext,
    directory: &std::path::Path,
) -> (AnyWindowHandle, Entity<Shell>) {
    let path = support::avif_fixture(directory);
    let options = ShellOptions {
        images: Some(support::service(&[])),
        ..ShellOptions::default()
    };
    let (window, shell) = support::open_shell_with(cx, options);
    assert_eq!(zoom(cx, window), None, "no zoom without a photo");
    shell.update(cx, |shell, cx| shell.open_image(path, cx));
    (window, shell)
}

#[gpui::test]
fn zoom_commands_change_the_zoom_label(cx: &mut TestAppContext) {
    let directory = temporary();
    let (window, _shell) = shell_with_a_photo(cx, directory.path());
    // The photo is smaller than the viewport: the fit shows it at 100 %, never enlarged.
    assert_eq!(zoom(cx, window).as_deref(), Some("ajusté · 100 %"));
    cx.dispatch_action(window, ZoomIn);
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 141 %"));
    cx.dispatch_action(window, ZoomIn);
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 200 %"));
    cx.dispatch_action(window, ZoomOut);
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 141 %"));
    cx.dispatch_action(window, ActualSize);
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 100 %"));
    cx.dispatch_action(window, FitPhoto);
    assert_eq!(zoom(cx, window).as_deref(), Some("ajusté · 100 %"));
    // Nothing smaller than the fit.
    cx.dispatch_action(window, ZoomOut);
    assert_eq!(zoom(cx, window).as_deref(), Some("ajusté · 100 %"));
    // Eight times is the limit: sixteen half-stops would be 256 times.
    for _ in 0..16 {
        cx.dispatch_action(window, ZoomIn);
    }
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 800 %"));
    cx.dispatch_action(window, ToggleFit);
    assert_eq!(zoom(cx, window).as_deref(), Some("ajusté · 100 %"));
}

/// In a window narrower than the photo, the fit is below 100 %, follows the window, and the toggle goes to 100 %
/// and back.
#[gpui::test]
fn the_fit_follows_the_window_and_the_toggle_goes_to_actual_size(cx: &mut TestAppContext) {
    let directory = temporary();
    let (window, shell) = shell_with_a_photo(cx, directory.path());
    assert_eq!(zoom(cx, window).as_deref(), Some("ajusté · 100 %"));
    cx.simulate_window_resize(window, NARROW);
    let fitted = zoom(cx, window).unwrap_or_default();
    let width = physical_width(cx, window, &shell);
    assert!(width < 256.0, "the viewport is narrower than the photo: {width}");
    assert_eq!(fitted, format!("ajusté · {:.0} %", width / 256.0 * 100.0));

    cx.dispatch_action(window, ToggleFit);
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 100 %"));
    // Not fitted: the zoom no longer follows the window.
    cx.simulate_window_resize(window, NARROWER);
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 100 %"));
    cx.dispatch_action(window, ToggleFit);
    let narrower = zoom(cx, window).unwrap_or_default();
    assert!(
        narrower.starts_with("ajusté · ") && narrower != fitted,
        "{narrower}"
    );
}

/// The pointer: a double-click goes to 100 % and back, a wheel zooms, and a trackpad scroll moves the photo
/// without changing the zoom.
#[gpui::test]
fn the_pointer_drives_the_view(cx: &mut TestAppContext) {
    let directory = temporary();
    let (window, _shell) = shell_with_a_photo(cx, directory.path());
    assert_eq!(zoom(cx, window).as_deref(), Some("ajusté · 100 %"));
    cx.simulate_window_resize(window, NARROW);
    let fitted = zoom(cx, window).unwrap_or_default();
    assert_ne!(fitted, "ajusté · 100 %");

    let _ = cx.update_window(window, |_, window, cx| window.double_click("viewport", cx));
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 100 %"));
    // A trackpad scroll gives pixels: it pans.
    let _ = cx.update_window(window, |_, window, cx| {
        window.scroll("viewport", ScrollDelta::Pixels(point(px(-30.0), px(0.0))), cx);
    });
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 100 %"));
    // A wheel gives lines: two notches are half a stop.
    let _ = cx.update_window(window, |_, window, cx| {
        window.scroll("viewport", ScrollDelta::Lines(point(0.0, 2.0)), cx);
    });
    assert_eq!(zoom(cx, window).as_deref(), Some("zoom 141 %"));
    let _ = cx.update_window(window, |_, window, cx| window.double_click("viewport", cx));
    assert_eq!(zoom(cx, window), Some(fitted));
}

#[gpui::test]
fn gallery_buttons_page_pin_and_return_to_the_selected_photo(cx: &mut TestAppContext) {
    use viewport_engine::LayoutMode;
    let directory = temporary();
    let path = support::avif_fixture(directory.path());
    for i in 1..=24 {
        std::fs::copy(&path, directory.path().join(format!("photo-{i}.avif")))
            .unwrap_or_else(|e| panic!("fixture copy: {e}"));
    }
    let (window, shell) = support::open_shell_with(
        cx,
        ShellOptions {
            images: Some(support::service(&[])),
            ..ShellOptions::default()
        },
    );
    shell.update(cx, |shell, cx| shell.open_path(path, cx));
    support::draw(cx, window);
    for (id, mode) in [
        ("layout-grid", LayoutMode::Grid),
        ("layout-next", LayoutMode::Grid),
        ("layout-canvas", LayoutMode::Canvas),
        ("layout-compare", LayoutMode::Compare),
        ("layout-reference", LayoutMode::Compare),
        ("layout-focus", LayoutMode::Focus),
    ] {
        assert!(
            cx.update_window(window, |_, window, cx| window.click(id, cx))
                .is_ok()
        );
        support::draw(cx, window);
        assert_eq!(shell.read_with(cx, |s, _| s.host.layout_mode()), mode);
    }
    assert_eq!(
        shell.read_with(cx, |s, _| s.position_label()).as_deref(),
        Some("25 / 25")
    );
}

#[gpui::test]
fn canvas_pointer_and_history_buttons_share_the_persisted_gesture(cx: &mut TestAppContext) {
    use infinite_viewer_gpui::identity::Paths;
    let photos = temporary();
    let data = temporary();
    let path = support::avif_fixture(photos.path());
    let paths = Paths {
        data: data.path().into(),
        logs: data.path().join("logs"),
        previews: data.path().join("previews"),
        catalog: data.path().join("catalog"),
    };
    let (window, shell) = support::open_shell_with(
        cx,
        ShellOptions {
            paths: Some(paths),
            images: Some(support::service(&[])),
            ..ShellOptions::default()
        },
    );
    let click = |cx: &mut TestAppContext, id: &'static str| {
        assert!(cx.update_window(window, |_, w, cx| w.click(id, cx)).is_ok());
        support::draw(cx, window);
    };
    shell.update(cx, |s, cx| s.open_path(path.clone(), cx));
    support::draw(cx, window);
    click(cx, "layout-canvas");
    let bounds = shell
        .read_with(cx, |s, _| s.host.bounds())
        .unwrap_or_else(|| panic!("viewport"));
    let from = bounds.origin + point(px(100.0), px(100.0));
    assert!(
        cx.update_window(window, |_, w, cx| w.drag(
            from,
            from + point(px(85.0), px(24.0)),
            cx
        ))
        .is_ok()
    );
    support::draw(cx, window);
    let cursor = || {
        let db =
            rusqlite::Connection::open(data.path().join("canvas.sqlite3")).unwrap_or_else(|e| panic!("{e}"));
        db.query_row("SELECT cursor FROM boards", [], |row| row.get::<_, i64>(0))
            .unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(cursor(), 1);
    let primary = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    for (chord, expected) in [(format!("{primary}-z"), 0), (format!("{primary}-shift-z"), 1)] {
        assert!(cx.update_window(window, |_, w, cx| w.press(&chord, cx)).is_ok());
        support::draw(cx, window);
        assert_eq!(cursor(), expected, "{chord}");
    }
    shell.update(cx, |s, cx| s.open_path(path, cx));
    support::draw(cx, window);
    click(cx, "layout-canvas");
    click(cx, "canvas-undo");
    assert_eq!(cursor(), 0);
    click(cx, "canvas-redo");
    assert_eq!(cursor(), 1);
    click(cx, "canvas-frame-new");
    assert!(
        cx.update_window(window, |_, w, cx| w.input("Été à Nantes", cx))
            .is_ok()
    );
    support::draw(cx, window);
    click(cx, "canvas-frame-save");
    assert_eq!(cursor(), 2);
    let db = rusqlite::Connection::open(data.path().join("canvas.sqlite3")).unwrap_or_else(|e| panic!("{e}"));
    let (id, title): ([u8; 16], String) = db
        .query_row("SELECT id,title FROM frame_edits WHERE step=2", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(title, "Été à Nantes");
    let label_id = format!("frame-{}", uuid::Uuid::from_bytes(id));
    assert!(
        cx.update_window(window, |_, w, cx| w
            .click(ui_kit::SharedString::from(label_id), cx))
            .is_ok()
    );
    support::draw(cx, window);
    click(cx, "canvas-frame-remove");
    assert_eq!(cursor(), 3);
    click(cx, "canvas-undo");
    assert_eq!(cursor(), 2);
}

/// 50,000 real directory entries sharing one valid HDR fixture. Separate inodes limit the link count.
#[gpui::test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "GPUI accepts screen coordinates as f32"
)]
fn spatial_canvas_browses_and_edits_fifty_thousand_photos(cx: &mut TestAppContext) {
    use ui_kit::testing::ClickOptions;
    let photos = temporary();
    let data = temporary();
    let fixture = support::avif_fixture(photos.path());
    let mut source = fixture.clone();
    for i in 1..50_000 {
        let path = photos.path().join(format!("{i:05}.avif"));
        if i % 1000 == 0 {
            std::fs::copy(&fixture, &path).unwrap_or_else(|e| panic!("{e}"));
            source = path;
        } else {
            std::fs::hard_link(&source, path).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    let (window, shell) = support::open_shell_with(
        cx,
        ShellOptions {
            paths: Some(infinite_viewer_gpui::identity::Paths {
                data: data.path().into(),
                logs: data.path().join("logs"),
                previews: data.path().join("preview"),
                catalog: data.path().join("catalog"),
            }),
            images: Some(support::service(&[])),
            ..ShellOptions::default()
        },
    );
    shell.update(cx, |s, cx| s.open_path(fixture, cx));
    support::draw(cx, window);
    let click = |cx: &mut TestAppContext, id: &'static str| {
        assert!(cx.update_window(window, |_, w, cx| w.click(id, cx)).is_ok());
        support::draw(cx, window);
    };
    click(cx, "layout-canvas");
    assert!(shell.read_with(cx, |s, _| s.host.canvas_layouts().canvas_overview()));
    for _ in 0..4 {
        let (overview, poses) = shell.read_with(cx, |s, _| {
            let l = s.host.canvas_layouts();
            (l.canvas_overview(), l.poses())
        });
        assert!(poses.len() <= 96);
        if !overview {
            break;
        }
        let pose = poses
            .iter()
            .max_by_key(|p| p.key)
            .unwrap_or_else(|| panic!("empty overview"));
        let [x, y] = pose.rect.center();
        assert!(
            cx.update_window(window, |_, w, cx| w.click_with_options(
                "viewport",
                ClickOptions::new()
                    .with_count(2)
                    .with_offset(point(px(x as f32), px(y as f32))),
                cx
            ))
            .is_ok()
        );
        support::draw(cx, window);
    }
    let (bounds, poses, view) = shell.read_with(cx, |s, _| {
        let l = s.host.canvas_layouts();
        assert!(!l.canvas_overview());
        (s.host.bounds(), l.poses(), l.canvas_view())
    });
    let bounds = bounds.unwrap_or_else(|| panic!("missing viewport"));
    let pose = poses
        .iter()
        .find(|p| {
            p.key > 24 && {
                let [x, y] = p.rect.center();
                x > 20.0
                    && y > 20.0
                    && x + 20.0 < f64::from(f32::from(bounds.size.width))
                    && y + 20.0 < f64::from(f32::from(bounds.size.height))
            }
        })
        .unwrap_or_else(|| panic!("no detail photo for {view:?}"));
    let [x, y] = pose.rect.center();
    let from = bounds.origin + point(px(x as f32), px(y as f32));
    assert!(
        cx.update_window(window, |_, w, cx| w.drag(
            from,
            from + point(px(12.0), px(9.0)),
            cx
        ))
        .is_ok()
    );
    support::draw(cx, window);
    let db = rusqlite::Connection::open(data.path().join("canvas.sqlite3")).unwrap_or_else(|e| panic!("{e}"));
    let cursor = || {
        db.query_row("SELECT cursor FROM boards", [], |row| row.get::<_, i64>(0))
            .unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(cursor(), 1);
    click(cx, "canvas-undo");
    assert_eq!(cursor(), 0);
    cx.dispatch_action(window, FitPhoto);
    support::draw(cx, window);
    assert!(shell.read_with(cx, |s, _| s.host.canvas_layouts().canvas_overview()));
}
