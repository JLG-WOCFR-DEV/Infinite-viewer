//! Headless tests of the main window, through the production keymap and menus (phase 0 chrome spike, tests 2, 3,
//! 8, 10 and 11, ported to the v2 shell).

#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]
#![allow(
    clippy::future_not_send,
    reason = "GPUI test futures run on the single-threaded test executor"
)]

mod support;

use std::time::Duration;

use infinite_viewer_gpui::catalog;
use infinite_viewer_gpui::error::ViewerError;
use infinite_viewer_gpui::image_service::{ImageInfo, ImageState};
use infinite_viewer_gpui::shell::help_rows;
use infinite_viewer_gpui::viewport_host::ViewportHost;
use media_transport::TransportError;
use ui_kit::gpui;
use ui_kit::testing::{TestAppContext, TestAppContextExt as _, TestQueryExt as _, TestWindowExt as _};
use ui_kit::theme::{self, Mode};
use ui_kit::{AppContext as _, DIALOG_ID, Role, has_dialog};
use viewport_surface::SurfaceError;

#[gpui::test]
fn search_field_filters_the_sources(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    shell.update(cx, |shell, cx| shell.set_catalog(Ok(support::summary()), cx));
    support::draw(cx, window);
    let typed = cx.update_window(window, |_, window, cx| {
        window.press("secondary-f", cx);
        // Accent-insensitive: "ete" finds "Été 2024".
        window.input("ete", cx);
        assert_eq!(window.find("toolbar-search").value(), Some("ete"));
    });
    assert!(typed.is_ok());
    cx.run_until_parked();
    shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.visible_sources(cx), ["Été 2024"]);
        assert_eq!(shell.last_command(), "Filtrer les sources");
    });
}

#[gpui::test]
fn plain_key_shortcuts_type_text_in_the_search_field(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    let typed = cx.update_window(window, |_, window, cx| {
        window.press("secondary-f", cx);
        window.press("?", cx);
        window.press("s", cx);
        has_dialog(window, cx)
    });
    assert_eq!(typed.ok(), Some(false), "? opened the help while typing");
    cx.run_until_parked();
    shell.read_with(cx, |shell, cx| {
        assert!(shell.sidebar_open(), "s toggled the sidebar while typing");
        assert_eq!(shell.search_value(cx).as_ref(), "?s");
    });
}

#[gpui::test]
async fn palette_ranks_accent_insensitively_and_runs_the_command(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    assert_eq!(cx.update(|cx| theme::mode(cx)), Mode::Light);
    let _ = cx.update_window(window, |_, window, cx| window.press("secondary-k", cx));
    cx.wait_for(window, Duration::from_secs(1), |window, _| {
        window.try_find(DIALOG_ID).is_some()
    })
    .await;
    let _ = cx.update_window(window, |_, window, cx| {
        // "thème" without its accent, as a subsequence: substring matching cannot find it.
        window.input("bascthm", cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press("enter", cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| theme::mode(cx)), Mode::Dark);
    shell.read_with(cx, |shell, _| assert_eq!(shell.last_command(), "Thème"));
    let closed = cx.update_window(window, |_, window, cx| has_dialog(window, cx));
    assert_eq!(closed.ok(), Some(false), "the palette closes after running");
}

#[gpui::test]
fn shortcuts_toggle_the_sidebar_and_the_theme(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    let _ = cx.update_window(window, |_, window, cx| {
        assert!(window.try_find("sidebar").is_some());
        window.press("secondary-b", cx);
        window.press("secondary-shift-l", cx);
    });
    support::draw(cx, window);
    shell.read_with(cx, |shell, _| assert!(!shell.sidebar_open()));
    assert_eq!(cx.update(|cx| theme::mode(cx)), Mode::Dark);
    let _ = cx.update_window(window, |_, window, cx| window.press("secondary-b", cx));
    shell.read_with(cx, |shell, _| assert!(shell.sidebar_open()));
}

#[gpui::test]
async fn question_mark_opens_the_shortcut_help(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    let _ = cx.update_window(window, |_, window, cx| window.press("?", cx));
    cx.wait_for(window, Duration::from_secs(1), |window, _| {
        window.try_find("shortcut-help").is_some()
    })
    .await;
    let _ = cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(has_dialog(window, cx));
        let grid = window.find("shortcut-help");
        assert_eq!(grid.role(), Some(Role::Grid));
        assert_eq!(grid.label(), Some("Raccourcis clavier"));
        assert!(
            window.try_find_by_label("Palette de commandes, ⌘K").is_some()
                || window.try_find_by_label("Palette de commandes, Ctrl+K").is_some(),
            "the help lists the palette with its shortcut"
        );
    });
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.last_command(), "Aide des raccourcis");
    });
    assert!(help_rows(true).len() >= 10);
}

#[gpui::test]
fn chrome_regions_and_controls_have_accessible_names(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    shell.update(cx, |shell, cx| shell.set_catalog(Ok(support::summary()), cx));
    support::draw(cx, window);
    let _ = cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("toolbar").role(), Some(Role::Toolbar));
        assert_eq!(window.find("sidebar").role(), Some(Role::Navigation));
        assert_eq!(window.find("status-bar").role(), Some(Role::Status));
        assert_eq!(window.find("toolbar-search").label(), Some("Filtrer les sources"));
        assert_eq!(window.find("toolbar-sidebar").checked(), Some(true));
        assert_eq!(window.find("sources").role(), Some(Role::Grid));
        assert!(
            window
                .try_find_by_label("Été 2024, 1\u{202f}204 photos")
                .is_some()
        );
        assert!(window.try_find_by_label("Voyages, 3 photos").is_some());
    });
}

#[gpui::test]
fn status_bar_reports_the_catalogue(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    let loading = cx.update_window(window, |_, window, _| {
        window.find("status-catalog").label().map(ToOwned::to_owned)
    });
    assert_eq!(loading.ok().flatten().as_deref(), Some("Lecture du catalogue…"));
    shell.update(cx, |shell, cx| shell.set_catalog(Ok(support::summary()), cx));
    support::draw(cx, window);
    let ready = cx.update_window(window, |_, window, _| {
        window.find("status-catalog").label().map(ToOwned::to_owned)
    });
    assert_eq!(
        ready.ok().flatten().as_deref(),
        Some("1\u{202f}294 photos · 3 sources · catalogue en lecture seule")
    );
}

#[gpui::test]
fn catalogue_errors_reach_the_status_bar_as_sentences(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    shell.update(cx, |shell, cx| {
        shell.set_catalog(Err(ViewerError::CatalogMissing), cx);
    });
    support::draw(cx, window);
    let shown = cx.update_window(window, |_, window, _| {
        window.find("status-catalog").label().map(ToOwned::to_owned)
    });
    assert_eq!(
        shown.ok().flatten().as_deref(),
        Some(ViewerError::CatalogMissing.user_message())
    );
    let _ = cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find("sources").is_none(),
            "no table without a catalogue"
        );
    });
}

#[gpui::test]
fn a_fixture_catalogue_is_read_and_summarised(cx: &mut TestAppContext) {
    let temporary = match tempfile::tempdir() {
        Ok(temporary) => temporary,
        Err(error) => panic!("tempdir: {error}"),
    };
    let path = support::fixture_catalog(temporary.path(), "library");
    let summary = match catalog::read_summary(&path) {
        Ok(summary) => summary,
        Err(error) => panic!("read_summary: {error}"),
    };
    assert_eq!((summary.photos, summary.sources), (3, 2));
    let (window, shell) = support::open_shell(cx);
    shell.update(cx, |shell, cx| shell.set_catalog(Ok(summary), cx));
    support::draw(cx, window);
    let shown = cx.update_window(window, |_, window, _| {
        window.find("status-catalog").label().map(ToOwned::to_owned)
    });
    assert_eq!(
        shown.ok().flatten().as_deref(),
        Some("3 photos · 2 sources · catalogue en lecture seule")
    );
}

/// P1.9: in an X11 session the layer is refused. The viewport must not stay a transparent hole under the chrome.
#[gpui::test]
fn a_refused_layer_leaves_an_opaque_viewport_that_says_so(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    shell.update(cx, |shell, cx| {
        shell.host = ViewportHost::unavailable(SurfaceError::Unsupported(
            "X11 session: no below-parent native child exists".into(),
        ));
        cx.notify();
    });
    support::draw(cx, window);
    let _ = cx.update_window(window, |_, window, _| {
        assert_eq!(
            window.find("viewport").label(),
            Some("Viewport : couche HDR indisponible")
        );
    });
    shell.read_with(cx, |shell, _| {
        let status = shell.host.status();
        assert!(
            status.contains("X11 session"),
            "the status bar gives the reason: {status}"
        );
    });
}

fn status_image(cx: &mut TestAppContext, window: ui_kit::AnyWindowHandle) -> Option<String> {
    support::draw(cx, window);
    cx.update_window(window, |_, window, _| {
        window
            .try_find("status-image")
            .and_then(|item| item.label().map(ToOwned::to_owned))
    })
    .ok()
    .flatten()
}

/// Lot A1: the status bar shows the image service's semantic state, named for assistive technology.
#[gpui::test]
fn status_bar_reports_the_image_state(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    assert_eq!(status_image(cx, window), None, "nothing before a request");
    shell.update(cx, |shell, cx| {
        let state = ImageState::Decoding {
            file_name: "Plage.exr".to_owned(),
        };
        shell.set_image(state, cx);
    });
    assert_eq!(
        status_image(cx, window).as_deref(),
        Some("Plage.exr · décodage en cours…")
    );
    // Lot A2: the cached preview is shown while the full image decodes, and says it is a preview.
    shell.update(cx, |shell, cx| {
        let info = ImageInfo {
            file_name: "Plage.exr".to_owned(),
            width: 2048,
            height: 1365,
            codec: "openexr".to_owned(),
            bits_per_sample: 16,
            float_samples: true,
        };
        shell.set_image(ImageState::Preview(info), cx);
    });
    assert_eq!(
        status_image(cx, window).as_deref(),
        Some(
            "Plage.exr · aperçu 2\u{202f}048 × 1\u{202f}365 px · OpenEXR 16 bits flottants · décodage en cours…"
        )
    );
    shell.update(cx, |shell, cx| {
        let info = ImageInfo {
            file_name: "Plage.exr".to_owned(),
            width: 6000,
            height: 4000,
            codec: "openexr".to_owned(),
            bits_per_sample: 16,
            float_samples: true,
        };
        shell.set_image(ImageState::Ready(info), cx);
    });
    assert_eq!(
        status_image(cx, window).as_deref(),
        Some("Plage.exr · 6\u{202f}000 × 4\u{202f}000 px · OpenEXR 16 bits flottants · prêt")
    );
    let _ = cx.update_window(window, |_, window, _| {
        assert_eq!(window.find("status-image").role(), Some(Role::Label));
    });
    shell.update(cx, |shell, cx| {
        let state = ImageState::Failed {
            file_name: "Plage.exr".to_owned(),
            error: ViewerError::WorkerDied(TransportError::WorkerExited),
        };
        shell.set_image(state, cx);
    });
    assert_eq!(
        status_image(cx, window).as_deref(),
        Some("Plage.exr · Le décodeur s’est arrêté sur ce fichier ; il redémarre à la prochaine ouverture.")
    );
}

/// `AGENTS.md`: image pixels never enter chrome state. The shell names no type that carries them.
#[test]
fn the_shell_names_no_pixel_type() {
    let shell = include_str!("../src/shell.rs");
    for name in [
        "decoded_image",
        "DecodedImage",
        "SampleBuffer",
        "GainMap",
        "media_transport",
        "DecodeClient",
    ] {
        assert!(!shell.contains(name), "shell.rs names `{name}`");
    }
}
