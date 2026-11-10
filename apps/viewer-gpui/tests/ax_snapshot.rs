//! Versioned snapshot of the accessibility semantics of the main window (AGENTS.md, v2: explain every diff).
//!
//! GPUI's test platform has no `AccessKit` adapter, so this reads what GPUI Kit's test layer observes (role,
//! accessible name and states), not a platform tree; the macOS `--dump-ax` probe compares the real
//! `NSAccessibility` tree (lot P1.8). Bounds and generated IDs are left out so layout tweaks do not churn it.
//!
//! Regenerate after an intended change with `UPDATE_AX_SNAPSHOT=1`, then review the diff.

#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::fmt::Write as _;
use std::path::Path;

use infinite_viewer_gpui::image_service::{ImageInfo, ImageState};
use ui_kit::AppContext as _;
use ui_kit::gpui;
use ui_kit::testing::{ElementSnapshot, TestAppContext, TestQueryExt as _};

const SNAPSHOT: &str = "tests/snapshots/shell.ax.txt";

fn describe(element: &ElementSnapshot) -> String {
    let mut line = element
        .role()
        .map_or_else(|| "Unknown".to_owned(), |role| format!("{role:?}"));
    if let Some(label) = element.label() {
        let _ = write!(line, " \"{label}\"");
    }
    for (name, state) in [
        ("selected", element.selected()),
        ("checked", element.checked()),
        ("disabled", element.disabled()),
    ] {
        if let Some(state) = state {
            let _ = write!(line, " {name}={state}");
        }
    }
    line
}

#[gpui::test]
fn the_shell_matches_its_accessibility_snapshot(cx: &mut TestAppContext) {
    let (window, shell) = support::open_shell(cx);
    shell.update(cx, |shell, cx| {
        shell.set_catalog(Ok(support::summary()), cx);
        // Lot A1: a decoded image's state, as `--decode` shows it.
        let info = ImageInfo {
            file_name: "Plage.avif".to_owned(),
            width: 4032,
            height: 3024,
            codec: "avif".to_owned(),
            bits_per_sample: 10,
            float_samples: false,
        };
        shell.set_image(ImageState::Ready(info), cx);
    });
    support::draw(cx, window);
    let actual = cx
        .update_window(window, |_, window, _| {
            window
                .elements()
                .iter()
                // GPUI gives an accessibility node only to an element with a role: a presentational frame
                // (the field's inner GPUI Component frame) may keep a label, but assistive technology never sees it.
                .filter(|element| element.role().is_some())
                .map(describe)
                .collect::<Vec<_>>()
                .join("\n")
                + "\n"
        })
        .unwrap_or_default();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SNAPSHOT);
    if std::env::var_os("UPDATE_AX_SNAPSHOT").is_some() {
        if let Err(error) = std::fs::write(&path, &actual) {
            panic!("cannot write {SNAPSHOT}: {error}");
        }
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        actual == expected,
        "accessibility semantics changed; review and regenerate with UPDATE_AX_SNAPSHOT=1\n--- expected\n{expected}--- actual\n{actual}"
    );
}
