//! Versioned snapshot of the accessibility semantics a ui-kit surface exposes (AGENTS.md, v2: explain every diff).
//!
//! GPUI's test platform has no AccessKit adapter, so this reads the observed elements GPUI Kit's test layer exposes
//! (role, accessible name and states) rather than a platform tree; the macOS `--dump-ax` probe compares the real
//! `NSAccessibility` tree (lot P1.8). Bounds and generated IDs are left out so layout tweaks do not churn it.
//!
//! Regenerate after an intended change with `UPDATE_AX_SNAPSHOT=1`, then review the diff.

#![allow(clippy::panic, reason = "GPUI test functions report failure by panicking")]

mod support;

use std::fmt::Write as _;
use std::path::Path;

use gpui_kit::prelude::*;
use gpui_kit::test::{ElementSnapshot, TestQueryExt as _};
use gpui_kit::{Context, Entity, IntoElement, Render, SharedString, TestAppContext, Window, div};
use ui_kit::{ButtonStyle, Table, TableColumn, TableSource, button, toggle_button};

const SNAPSHOT: &str = "tests/snapshots/library_surface.ax.txt";

struct Rows;

impl TableSource for Rows {
    fn columns(&self) -> &[TableColumn] {
        static COLUMNS: std::sync::OnceLock<Vec<TableColumn>> = std::sync::OnceLock::new();
        COLUMNS.get_or_init(|| vec![TableColumn::new("Nom", 240.0), TableColumn::new("Format", 80.0)])
    }

    fn row_count(&self) -> usize {
        3
    }

    fn cell_text(&self, row: usize, column: usize) -> SharedString {
        if column == 0 {
            format!("IMG_{row:04}.jpg").into()
        } else {
            "JPEG".into()
        }
    }
}

struct Surface {
    table: Entity<Table<Rows>>,
}

impl Render for Surface {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button("import", "Importer").style(ButtonStyle::Primary))
                    .child(toggle_button("show-grid", "Grille", true)),
            )
            .child(div().h_64().child(self.table.clone()))
    }
}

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
    if let Some(value) = element.value() {
        let _ = write!(line, " value=\"{value}\"");
    }
    line
}

#[gpui_kit::test]
fn library_surface_matches_its_accessibility_snapshot(cx: &mut TestAppContext) {
    let (window, surface) = support::open(cx, |_, cx| Surface {
        table: cx.new(|cx| Table::new("library", "Bibliothèque", Rows, cx)),
    });
    surface.update(cx, |surface, cx| {
        surface.table.update(cx, |table, cx| table.select(1, cx));
    });
    support::draw(cx, window);
    let actual = cx
        .update_window(window, |_, window, _| {
            window
                .elements()
                .iter()
                .filter(|element| element.role().is_some() || element.label().is_some())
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
